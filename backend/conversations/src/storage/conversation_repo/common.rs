use crate::model::ConversationRecordKind;
use crate::model::ConversationSession;
use crate::model::ConversationSessionListItem;
use crate::model::ConversationSourceKind;
use crate::model::ConversationStream;
use crate::model::NormalizedConversationSession;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

pub const CONVERSATION_IMPORT_BATCH_SIZE: usize = 8;

#[derive(Debug, Clone)]
pub struct RecentConversationSessionRecord {
    pub session: ConversationSessionListItem,
    pub last_activity_at: String,
    pub cwd: Option<String>,
    pub source_agent: String,
}

/// 内置来源的静态目录（只描述定义，不代表一定落库）。
///
/// 是否物化见 `seed_builtin_conversation_streams_sqlx`：只有对应当前租户已存在
/// 适配器的条目才会写成来源行。
pub(crate) fn builtin_sources(now: &str) -> Vec<ConversationStream> {
    vec![
        ConversationStream {
            id: "codex-live".to_string(),
            adapter_id: "codex".to_string(),
            name: "Codex local sessions".to_string(),
            kind: ConversationSourceKind::Live,
            location: "~/.codex".to_string(),
            config_json: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        ConversationStream {
            id: "claude-code-live".to_string(),
            adapter_id: "claude-code".to_string(),
            name: "Claude Code local sessions".to_string(),
            kind: ConversationSourceKind::Live,
            location: "~/.claude/projects".to_string(),
            config_json: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        ConversationStream {
            id: "opencode-live".to_string(),
            adapter_id: "opencode".to_string(),
            name: "OpenCode local sessions".to_string(),
            kind: ConversationSourceKind::Live,
            location: "~/.local/share/opencode/opencode.db".to_string(),
            config_json: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        ConversationStream {
            id: "codebuddy-live".to_string(),
            adapter_id: "codebuddy".to_string(),
            name: "CodeBuddy local sessions".to_string(),
            kind: ConversationSourceKind::Live,
            location: "~/.codebuddy".to_string(),
            config_json: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        ConversationStream {
            id: "antigravity-live".to_string(),
            adapter_id: "antigravity".to_string(),
            name: "Antigravity local sessions".to_string(),
            kind: ConversationSourceKind::Live,
            location: "~/.gemini/antigravity-ide/brain".to_string(),
            config_json: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
        ConversationStream {
            id: "zcode-live".to_string(),
            adapter_id: "zcode".to_string(),
            name: "ZCode local sessions".to_string(),
            kind: ConversationSourceKind::Sqlite,
            location: "~/.zcode/cli/db/db.sqlite".to_string(),
            config_json: None,
            created_at: now.to_string(),
            updated_at: now.to_string(),
        },
    ]
}

pub use super::row_mappers::*;

// 内部运行时目录白名单：只有真正落在应用运行时工作区里的会话才丢弃。
// 不能用 `.assetiweave` 前缀判定——用户的正常会话读 memory / 写 library 时
// projectPath 也会指向 `~/.assetiweave/...`，用前缀会把用户会话整条吞掉。
const INTERNAL_EXECUTION_DIR_SEGMENTS: [&str; 8] = [
    "/agent-executions/",
    "/agent-runs/",
    "/agent-runtimes/",
    "/smoke_workspace/",
    "/.system_generated/",
    "/test-scratch/",
    "/execution-scratch/",
    "/assetiweave-probe/",
];

/// 探活临时目录的唯一父段名。
///
/// 裸 `probe` 是极常见的用户项目目录名，所以不能只按「路径里出现 `/probe/`」判定：
/// 只有当它后面还跟着至少一个子段（真实探活目录形如 `<cache>/probe/<pid>-<seq>`）时
/// 才算内部运行时工作区。
const PROBE_DIR_SEGMENT: &str = "/probe/";

pub(super) fn is_internal_execution_workspace_path(project_path: Option<&str>) -> bool {
    let Some(path) = project_path else {
        return false;
    };
    let normalized = path.replace('\\', "/").to_lowercase();
    // 补一个尾斜杠，兼容路径正好停在运行时目录名上的情况。
    let padded = format!("{normalized}/");
    if INTERNAL_EXECUTION_DIR_SEGMENTS
        .iter()
        .any(|segment| padded.contains(segment))
    {
        return true;
    }
    // `/probe/` 必须后面还有内容：路径恰好停在 `probe` 上时用户项目目录不能被吞掉。
    padded
        .find(PROBE_DIR_SEGMENT)
        .is_some_and(|index| index + PROBE_DIR_SEGMENT.len() < padded.len())
}

/// 把单个路径折叠为便携锚点（`/Users/me/x` → `~/x`）。
///
/// `project_path` / `source_locator` / `last_cwd` 都由外部 adapter 的原生输出带进来，
/// 天生是主机绝对路径。直接落库有三个后果：
/// 1. 同一项目在不同批次、不同机器的字符串不同，前端按 `project_path` 分组的键会裂成多组；
/// 2. `is_session_unchanged` 的字符串比较会在「锚点 vs 绝对路径」之间反复判定为已变更而回写，
///    折叠永远稳不住；
/// 3. 数据库无法跨机器迁移。
///
/// 契约见 ADR-0020：写入一律折叠，展示层由前端 `abbreviateHomePath` 还原，
/// 需要真实文件路径时再走 `expand_path`。无法折叠的路径（`/tmp`、外接卷）原样保留。
pub(super) fn fold_path_for_storage(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    asset_core::db::path_codec::normalize_path_for_storage(trimmed)
        .unwrap_or_else(|_| trimmed.to_string())
}

/// `Option` 形态的 `fold_path_for_storage`：空值与全空白折叠为 `None`。
pub(crate) fn fold_optional_path(raw: Option<&str>) -> Option<String> {
    raw.map(fold_path_for_storage)
        .filter(|value| !value.is_empty())
}

pub(super) fn is_droppable_internal_session(
    normalized: &NormalizedConversationSession,
    session: &ConversationSession,
) -> bool {
    is_internal_execution_workspace_path(session.project_path.as_deref())
        || is_internal_execution_workspace_path(normalized.project_path.as_deref())
}

pub(crate) fn conversation_session_from_normalized(
    source: &ConversationStream,
    normalized: &NormalizedConversationSession,
    now: &str,
) -> ConversationSession {
    let is_agent_workspace =
        is_internal_execution_workspace_path(normalized.project_path.as_deref());
    let execution_origin = normalized.execution_origin.clone().unwrap_or_else(|| {
        if is_agent_workspace {
            "internal_agent".to_string()
        } else {
            "user".to_string()
        }
    });
    let execution_purpose = normalize_execution_purpose(source, &execution_origin, normalized);
    let is_subagent = execution_origin == super::super::subagent::SUBAGENT_EXECUTION_ORIGIN;
    let user_visible = normalized
        .user_visible
        .unwrap_or(!is_subagent && !execution_origin.starts_with("internal_"));

    ConversationSession {
        id: stable_id(
            "conversation-session",
            &[&source.id, &normalized.external_id],
        ),
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        external_id: normalized.external_id.clone(),
        title: normalized
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Untitled session")
            .to_string(),
        project_path: fold_optional_path(normalized.project_path.as_deref()),
        started_at: normalized.started_at.clone(),
        updated_at: normalized.updated_at.clone(),
        source_locator: fold_optional_path(normalized.source_locator.as_deref()),
        source_fingerprint: normalized.source_fingerprint.clone(),
        missing: false,
        created_at: now.to_string(),
        imported_at: now.to_string(),
        execution_origin,
        execution_purpose,
        user_visible,
        last_cwd: derive_session_last_cwd(&normalized.turns),
    }
}

/// 子代理会话的 `execution_purpose` 归一。
///
/// 适配器只知道父会话的 `external_id`（宿主视角的标识），父会话主键要到入库侧
/// 才能由 `stable_id("conversation-session", [source_id, parent_external_id])` 算出。
/// 这里把两者都落进 `execution_purpose`：`parent_external_id` 供溯源展示，
/// `parent_session_id` 供父快照整包替换时做孤儿子会话对账。
fn normalize_execution_purpose(
    source: &ConversationStream,
    execution_origin: &str,
    normalized: &NormalizedConversationSession,
) -> Option<String> {
    if execution_origin != super::super::subagent::SUBAGENT_EXECUTION_ORIGIN {
        return normalized.execution_purpose.clone();
    }
    let mut map = normalized
        .execution_purpose
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();

    let parent_external_id = ["parent_external_id", "parent_session_external_id"]
        .iter()
        .find_map(|key| {
            map.get(*key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        });
    let parent_session_id = ["parent_session_id", "parent_id"]
        .iter()
        .find_map(|key| {
            map.get(*key)
                .and_then(|value| value.as_str())
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .or_else(|| {
            parent_external_id.as_deref().map(|external_id| {
                super::super::subagent::derive_child_session_id(&source.id, external_id)
            })
        });

    if let Some(external_id) = parent_external_id {
        map.insert(
            "parent_external_id".to_string(),
            serde_json::Value::String(external_id),
        );
    }
    match parent_session_id {
        Some(parent_session_id) => {
            map.insert(
                "parent_session_id".to_string(),
                serde_json::Value::String(parent_session_id),
            );
        }
        None => {
            // 拿不到父会话标识时宁可留空，也不要伪造一个永远对不上的主键。
            map.remove("parent_session_id");
            map.remove("parent_id");
        }
    }
    Some(serde_json::to_string(&serde_json::Value::Object(map)).unwrap_or_default())
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ConversationRecordTables {
    pub(crate) sessions: &'static str,
    pub(crate) session_project_path_expr: &'static str,
    pub(crate) session_metadata_expr: &'static str,
    pub(crate) turns: &'static str,
    pub(crate) qa: &'static str,
    pub(crate) docs: &'static str,
    pub(crate) turn_id_prefix: &'static str,
    pub(crate) part_id_prefix: &'static str,
    pub(crate) is_web: bool,
}

impl ConversationRecordKind {
    pub(crate) fn tables(self) -> ConversationRecordTables {
        match self {
            ConversationRecordKind::Session => ConversationRecordTables {
                sessions: "conversation_sessions",
                session_project_path_expr: "s.project_path",
                session_metadata_expr: "s.execution_origin, s.execution_purpose, s.user_visible, s.last_cwd,",
                turns: "conversation_turns",
                qa: "conversation_turn_qa",
                docs: "conversation_turn_docs",
                turn_id_prefix: "conversation-turn-",
                part_id_prefix: "conversation-part",
                is_web: false,
            },
            ConversationRecordKind::Web => ConversationRecordTables {
                sessions: "web_record_sessions",
                session_project_path_expr: "NULL",
                session_metadata_expr: "NULL AS execution_origin, NULL AS execution_purpose, 1 AS user_visible, NULL AS last_cwd,",
                turns: "web_record_turns",
                qa: "web_record_turn_qa",
                docs: "web_record_turn_docs",
                turn_id_prefix: "web-record-turn-",
                part_id_prefix: "web-record-part",
                is_web: true,
            },
        }
    }
}

pub(crate) fn compact_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn normalize_query(query: Option<&str>) -> Option<String> {
    query
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase)
}

pub(super) fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Untitled prompt");
    let trimmed = line.trim();
    if trimmed.chars().count() > 96 {
        trimmed.chars().take(96).collect()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn search_prompt_title(prompt: &str) -> String {
    if prompt.trim().is_empty() {
        "Untitled prompt".to_string()
    } else {
        first_line(prompt)
    }
}

pub(crate) fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update(b"\0");
    }
    format!("{prefix}-{:x}", hasher.finalize())
}

pub(crate) async fn begin_immediate_with_retry(
    pool: &SqlitePool,
    max_attempts: usize,
) -> StoreResult<sqlx::Transaction<'static, sqlx::Sqlite>> {
    asset_core::db::begin_immediate_with_retry(pool, max_attempts).await
}

pub(crate) fn derive_session_last_cwd(
    turns: &[crate::model::NormalizedConversationTurn],
) -> Option<String> {
    let mut candidates = Vec::new();
    for turn in turns {
        if turn.prompt.trim().is_empty() {
            continue;
        }
        let ts = turn.ended_at.as_deref().or(turn.started_at.as_deref());
        for (part_idx, part) in turn.parts.iter().enumerate() {
            if let Some(ref cwd) = part.cwd {
                let trimmed = cwd.trim();
                if !trimmed.is_empty() {
                    candidates.push((ts, turn.turn_index, part_idx, trimmed.to_string()));
                }
            }
        }
    }
    if candidates.is_empty() {
        for turn in turns {
            let ts = turn.ended_at.as_deref().or(turn.started_at.as_deref());
            for (part_idx, part) in turn.parts.iter().enumerate() {
                if let Some(ref cwd) = part.cwd {
                    let trimmed = cwd.trim();
                    if !trimmed.is_empty() {
                        candidates.push((ts, turn.turn_index, part_idx, trimmed.to_string()));
                    }
                }
            }
        }
    }
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    candidates
        .into_iter()
        .next()
        .map(|(_, _, _, cwd)| fold_path_for_storage(&cwd))
        .filter(|cwd| !cwd.is_empty())
}

pub(crate) async fn update_conversation_session_last_cwd_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: &str,
    last_cwd: Option<&str>,
) -> StoreResult<()> {
    let Some((sid_bytes, _)) = crate::model::id::parse_canonical_session_id_parts(session_id)
    else {
        return Ok(());
    };
    sqlx::query("UPDATE conversation_sessions SET last_cwd = ?1 WHERE session_id = ?2")
        .bind(last_cwd)
        .bind(sid_bytes.as_slice())
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}
