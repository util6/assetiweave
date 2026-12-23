//! 对话清理候选的只读盘点（#306）。
//!
//! 一次调用给出「这个库里有哪三类该清理的会话」，并把被项目记忆主题树锚点
//! 引用过的候选显式标成 `protected`。
//!
//! # 只读边界
//!
//! 本模块只读，具体承诺是：
//! - **不写会话事实**：不插入/更新/删除 `conversation_sessions` / `turns` / `parts`；
//! - **不写墓碑**：不写 `conversation_cleanup_tombstones`；
//! - **不 bump 检索修订号**：不改 `conversation_search_index_state`；
//! - **不触碰记忆与 Markdown 文件**：记忆锚点装载走纯读路径
//!   （`memory_session_reference_index` → 内存合并），不改写 `.state/projects/*.json`、
//!   不删除历史 slug 文件、不刷新 `projects/*.md` 投影。
//!
//! 注意：CLI 引导阶段本身会跑 fold/converge/repair 并写 `app_settings` 标记，
//! 那属于全局启动语义，不在此模块的只读承诺范围内。
//!
//! 三类判定的优先级固定为 `missing_migrated` → `missing_stale` → `low_value_noise`，
//! 一条会话只归入一个分类，汇总计数因此可直接相加。

use crate::params::ConversationCleanupCandidateParams;
use asset_core::contracts::{AppError, AppResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

use crate::maintenance::cleanup_repo::list_conversation_cleanup_candidates_sqlx;
use crate::maintenance::cleanup_repo::ConversationCleanupCandidateFilter;
use crate::maintenance::cleanup_repo::ConversationCleanupCandidateRow;
use crate::service::ConversationsService;
use chrono::{DateTime, Utc};

/// 候选报告的结构版本，供下游脚本做兼容判断。
pub const CONVERSATION_CLEANUP_CANDIDATE_SCHEMA_VERSION: u32 = 1;
/// `missing` 会话默认保留宽限期（天）：宁可多留，不可误判僵尸。
pub const DEFAULT_STALE_GRACE_DAYS: u32 = 14;
/// 低价值会话默认允许的最大轮次数。
pub const DEFAULT_LOW_VALUE_MAX_TURNS: i64 = 1;
/// 低价值会话默认允许的最大首轮字符数（严格小于才命中）。
pub const DEFAULT_LOW_VALUE_MAX_CHARS: usize = 8;
/// 低价值会话默认允许的最大估算体积（字节）；达到或超过即不再判为噪声。
///
/// 这是一条安全护栏：短问候也可能产出长回答，仅看提问会误伤「问了 `hi`
/// 但拿到了几千字有效结论」的会话。默认 4 KiB 明显高于普通探活往返。
pub const DEFAULT_LOW_VALUE_MAX_BYTES: i64 = 4096;
/// 首轮摘要的截断长度。
pub const FIRST_PROMPT_SUMMARY_CHARS: usize = 120;

/// 默认的保守探活词表：只覆盖明显没有长期价值的问候与连通性测试。
///
/// 刻意不包含 `test` / `ok` 这类可用作正常短指令的词；调用方可用
/// `low_value_keywords` 整体覆盖。
pub const DEFAULT_LOW_VALUE_KEYWORDS: &[&str] = &[
    "hi",
    "hello",
    "hey",
    "ping",
    "/ping",
    "pilot_ok",
    "connection test",
    "connectivity test",
    "ping test",
    "test connection",
    "你好",
    "在吗",
    "测试连通",
    "连通性测试",
];

/// 候选分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationCleanupCandidateCategory {
    /// 已被 `t3code:<threadId>` 接管、只剩 `missing` 旧原生标识的迁移残留。
    MissingMigrated,
    /// 标记为 `missing` 且超过保留宽限期的僵尸记录。
    MissingStale,
    /// 低轮次、无实质产出、首轮命中探活词表或短于阈值的噪声会话。
    LowValueNoise,
}

impl ConversationCleanupCandidateCategory {
    pub const ALL: [Self; 3] = [
        Self::MissingMigrated,
        Self::MissingStale,
        Self::LowValueNoise,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingMigrated => "missing_migrated",
            Self::MissingStale => "missing_stale",
            Self::LowValueNoise => "low_value_noise",
        }
    }

    /// 解析 CLI / 外部调用方传入的分类名，兼容 `-` 与大小写。
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|category| category.as_str() == normalized)
    }

    /// 分类优先级：多分类命中时取 `missing_migrated > missing_stale > low_value_noise`。
    pub(crate) fn rank(self) -> u8 {
        match self {
            Self::MissingMigrated => 0,
            Self::MissingStale => 1,
            Self::LowValueNoise => 2,
        }
    }
}

impl std::fmt::Display for ConversationCleanupCandidateCategory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一条清理候选。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupCandidate {
    pub category: ConversationCleanupCandidateCategory,
    pub session_id: String,
    pub short_id: String,
    pub external_id: String,
    pub title: String,
    pub source_id: String,
    pub adapter_id: String,
    /// 最小轮次序号的提问，已折叠空白并截断到约 120 字。
    pub first_prompt: Option<String>,
    pub turn_count: i64,
    pub estimated_bytes: i64,
    pub missing: bool,
    pub execution_origin: String,
    /// 是否被项目记忆主题树节点（`source_session_id`）引用。
    pub memory_referenced: bool,
    /// 被记忆锚点引用的候选仍留在清单里，但默认受保护、不可清理。
    pub protected: bool,
}

/// 分类计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupCategoryCounts {
    pub missing_migrated: usize,
    pub missing_stale: usize,
    pub low_value_noise: usize,
}

/// 候选汇总（统计口径是「分类筛选后、分页前」的全集）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupCandidateSummary {
    pub category_counts: ConversationCleanupCategoryCounts,
    /// 全集的估算体积。
    pub estimated_bytes: i64,
    /// 实际可回收体积：排除被保护候选。
    pub reclaimable_bytes: i64,
    pub protected_count: usize,
}

/// 只读候选盘点报告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupCandidateReport {
    pub schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub requested_categories: Vec<ConversationCleanupCandidateCategory>,
    pub stale_grace_days: u32,
    pub low_value_max_turns: i64,
    pub low_value_max_chars: usize,
    /// 达到或超过此估算体积的会话不判 `low_value_noise`（安全护栏）。
    pub low_value_max_bytes: i64,
    pub limit: Option<usize>,
    pub offset: usize,
    /// 分类筛选后的候选总数（分页前）。
    pub total_count: usize,
    /// 本次返回的候选数（分页后）。
    pub returned_count: usize,
    pub summary: ConversationCleanupCandidateSummary,
    pub items: Vec<ConversationCleanupCandidate>,
}

impl ConversationsService {
    /// 只读盘点对话清理候选。
    ///
    /// `params.limit = None` 表示不截断；`Some(0)` 同样视为不截断，避免调用方
    /// 把「没设上限」误写成 0 后拿到空清单。
    pub async fn list_conversation_cleanup_candidates(
        &self,
        params: ConversationCleanupCandidateParams,
    ) -> AppResult<ConversationCleanupCandidateReport> {
        let requested_categories = resolve_categories(&params.categories)?;
        let stale_grace_days = params
            .noise
            .stale_grace_days
            .unwrap_or(DEFAULT_STALE_GRACE_DAYS);
        let low_value_max_turns = params
            .noise
            .low_value_max_turns
            .unwrap_or(DEFAULT_LOW_VALUE_MAX_TURNS);
        let low_value_max_chars = params
            .noise
            .low_value_max_chars
            .unwrap_or(DEFAULT_LOW_VALUE_MAX_CHARS);
        let low_value_max_bytes = params
            .noise
            .low_value_max_bytes
            .unwrap_or(DEFAULT_LOW_VALUE_MAX_BYTES);
        let keywords = resolve_keywords(&params.noise.low_value_keywords);
        let claimed_native_ids: HashSet<String> = params
            .noise
            .claimed_native_ids
            .iter()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect();
        let offset = params.offset.unwrap_or(0);
        let limit = params.limit.filter(|limit| *limit > 0);

        let rows = list_conversation_cleanup_candidates_sqlx(
            self.kernel.pool(),
            ConversationCleanupCandidateFilter {
                source_id: params.source_id.as_deref(),
                include_missing: true,
                include_hidden: false,
            },
        )
        .await?;

        // 记忆锚点一次全量装载：绝不逐条会话回查，也不在本模块碰文件系统。
        let memory_references = self
            .memory_references
            .referenced_session_ids()
            .await
            .map_err(AppError::from)?;

        // 「实质产出」只在低轮次候选里查一次，避免为明显不可能命中的会话付查询成本。
        let needs_activity_probe: Vec<String> = rows
            .iter()
            .filter(|row| !row.missing && row.turn_count <= low_value_max_turns)
            .map(|row| row.session_id.clone())
            .collect();
        let substantive_sessions = if needs_activity_probe.is_empty() {
            HashSet::new()
        } else {
            load_substantive_activity_sqlx(self.kernel.pool(), &needs_activity_probe).await?
        };

        let now = Utc::now();
        let mut candidates = Vec::new();
        for row in &rows {
            let Some(category) = classify_candidate(
                row,
                &claimed_native_ids,
                &substantive_sessions,
                &keywords,
                low_value_max_turns,
                low_value_max_chars,
                low_value_max_bytes,
                stale_grace_days,
                now,
            ) else {
                continue;
            };
            if !requested_categories.contains(&category) {
                continue;
            }
            let memory_referenced = memory_references.contains(&row.session_id)
                || memory_references.contains(&row.short_id);
            candidates.push(ConversationCleanupCandidate {
                category,
                session_id: row.session_id.clone(),
                short_id: row.short_id.clone(),
                external_id: row.external_id.clone(),
                title: row.title.clone(),
                source_id: row.source_id.clone(),
                adapter_id: row.adapter_id.clone(),
                first_prompt: summarize_first_prompt(row.first_prompt.as_deref()),
                turn_count: row.turn_count,
                estimated_bytes: row.estimated_bytes,
                missing: row.missing,
                execution_origin: row.execution_origin.clone(),
                memory_referenced,
                protected: memory_referenced,
            });
        }

        candidates.sort_by(|left, right| {
            left.category
                .rank()
                .cmp(&right.category.rank())
                .then_with(|| right.estimated_bytes.cmp(&left.estimated_bytes))
                .then_with(|| left.session_id.cmp(&right.session_id))
        });

        let summary = summarize_candidates(&candidates);
        let total_count = candidates.len();
        let page: Vec<ConversationCleanupCandidate> = candidates
            .into_iter()
            .skip(offset)
            .take(limit.unwrap_or(usize::MAX))
            .collect();
        let returned_count = page.len();

        Ok(ConversationCleanupCandidateReport {
            schema_version: CONVERSATION_CLEANUP_CANDIDATE_SCHEMA_VERSION,
            source_id: params.source_id.clone(),
            requested_categories,
            stale_grace_days,
            low_value_max_turns,
            low_value_max_chars,
            low_value_max_bytes,
            limit,
            offset,
            total_count,
            returned_count,
            summary,
            items: page,
        })
    }
}

/// 多个入口共享的分类解析：空入参表示三类全要，未知分类以校验错误拒绝。
pub(crate) fn resolve_categories(
    requested: &[String],
) -> AppResult<Vec<ConversationCleanupCandidateCategory>> {
    if requested.is_empty() {
        return Ok(ConversationCleanupCandidateCategory::ALL.to_vec());
    }
    let mut categories = Vec::new();
    for value in requested {
        let Some(category) = ConversationCleanupCandidateCategory::parse(value) else {
            return Err(AppError::Validation(format!(
                "unknown cleanup candidate category `{value}`; expected one of missing_migrated, missing_stale, low_value_noise"
            )));
        };
        if !categories.contains(&category) {
            categories.push(category);
        }
    }
    Ok(categories)
}

fn resolve_keywords(overrides: &[String]) -> HashSet<String> {
    let source: Vec<&str> = if overrides.is_empty() {
        DEFAULT_LOW_VALUE_KEYWORDS.to_vec()
    } else {
        overrides.iter().map(String::as_str).collect()
    };
    source
        .into_iter()
        .map(normalize_prompt_text)
        .filter(|keyword| !keyword.is_empty())
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn classify_candidate(
    row: &ConversationCleanupCandidateRow,
    claimed_native_ids: &HashSet<String>,
    substantive_sessions: &HashSet<String>,
    keywords: &HashSet<String>,
    low_value_max_turns: i64,
    low_value_max_chars: usize,
    low_value_max_bytes: i64,
    stale_grace_days: u32,
    now: DateTime<Utc>,
) -> Option<ConversationCleanupCandidateCategory> {
    if row.missing {
        if claimed_native_ids.contains(&row.external_id) {
            return Some(ConversationCleanupCandidateCategory::MissingMigrated);
        }
        if missing_is_stale(row, stale_grace_days, now) {
            return Some(ConversationCleanupCandidateCategory::MissingStale);
        }
        return None;
    }
    if row.turn_count <= low_value_max_turns
        && !substantive_sessions.contains(&row.session_id)
        // 安全护栏：产出体积达到阈值就不判噪声，避免「短问候 + 长回答」被误伤。
        && row.estimated_bytes < low_value_max_bytes
        && prompt_is_low_value(row.first_prompt.as_deref(), keywords, low_value_max_chars)
    {
        return Some(ConversationCleanupCandidateCategory::LowValueNoise);
    }
    None
}

fn missing_is_stale(
    row: &ConversationCleanupCandidateRow,
    stale_grace_days: u32,
    now: DateTime<Utc>,
) -> bool {
    let Some(missing_since) = missing_reference_time(row) else {
        return false;
    };
    let grace_seconds = i64::from(stale_grace_days).saturating_mul(86_400);
    (now - missing_since).num_seconds() >= grace_seconds
}

/// 缺失起点取 `imported_at`（标 `missing` 时会被刷新）与 `updated_at` 的较晚者，
/// 任一缺失或不合法时退回另一个；两者都不可解析则保守地不判僵尸。
fn missing_reference_time(row: &ConversationCleanupCandidateRow) -> Option<DateTime<Utc>> {
    let updated_at = row.updated_at.as_deref().and_then(parse_timestamp);
    let imported_at = parse_timestamp(&row.imported_at);
    match (updated_at, imported_at) {
        (Some(updated_at), Some(imported_at)) => Some(updated_at.max(imported_at)),
        (Some(updated_at), None) => Some(updated_at),
        (None, Some(imported_at)) => Some(imported_at),
        (None, None) => None,
    }
}

fn parse_timestamp(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|timestamp| timestamp.with_timezone(&Utc))
}

fn prompt_is_low_value(prompt: Option<&str>, keywords: &HashSet<String>, max_chars: usize) -> bool {
    let Some(prompt) = prompt else {
        return max_chars > 0;
    };
    let normalized = normalize_prompt_text(prompt);
    if normalized.is_empty() {
        return true;
    }
    if keywords.contains(&normalized) {
        return true;
    }
    normalized.chars().count() < max_chars
}

/// 小写、折叠空白、去掉首尾标点；用于词表比对，不改变展示用的原文。
fn normalize_prompt_text(text: &str) -> String {
    let lowered = text.to_lowercase();
    let mut normalized = String::with_capacity(lowered.len());
    let mut previous_was_space = false;
    for character in lowered.chars() {
        if character.is_whitespace() {
            if !previous_was_space && !normalized.is_empty() {
                normalized.push(' ');
                previous_was_space = true;
            }
        } else {
            normalized.push(character);
            previous_was_space = false;
        }
    }
    normalized
        .trim()
        .trim_matches(is_edge_punctuation)
        .to_string()
}

fn is_edge_punctuation(character: char) -> bool {
    character.is_ascii_punctuation()
        || matches!(
            character,
            '。' | '，'
                | '！'
                | '？'
                | '；'
                | '：'
                | '、'
                | '“'
                | '”'
                | '‘'
                | '’'
                | '（'
                | '）'
        )
}

fn summarize_first_prompt(prompt: Option<&str>) -> Option<String> {
    let prompt = prompt?;
    let collapsed = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let mut characters = collapsed.chars();
    let truncated: String = characters
        .by_ref()
        .take(FIRST_PROMPT_SUMMARY_CHARS)
        .collect();
    if characters.next().is_some() {
        Some(format!("{truncated}..."))
    } else {
        Some(truncated)
    }
}

fn summarize_candidates(
    candidates: &[ConversationCleanupCandidate],
) -> ConversationCleanupCandidateSummary {
    let mut summary = ConversationCleanupCandidateSummary::default();
    for candidate in candidates {
        match candidate.category {
            ConversationCleanupCandidateCategory::MissingMigrated => {
                summary.category_counts.missing_migrated += 1
            }
            ConversationCleanupCandidateCategory::MissingStale => {
                summary.category_counts.missing_stale += 1
            }
            ConversationCleanupCandidateCategory::LowValueNoise => {
                summary.category_counts.low_value_noise += 1
            }
        }
        summary.estimated_bytes += candidate.estimated_bytes;
        if candidate.protected {
            summary.protected_count += 1;
        } else {
            summary.reclaimable_bytes += candidate.estimated_bytes;
        }
    }
    summary
}

/// 一次性取出「有实质工具执行 / 文件变更 / 子代理派生」的会话标识（纯热表查询，零冷文档解压 #492）。
async fn load_substantive_activity_sqlx(
    pool: &sqlx::SqlitePool,
    session_ids: &[String],
) -> AppResult<HashSet<String>> {
    use crate::model::id::{
        format_canonical_session_id, parse_canonical_session_id_parts, SessionIdBytes,
        SessionIdTail,
    };
    use crate::model::ConversationRecordKind;
    use sqlx::Row;

    let bin_ids: Vec<SessionIdBytes> = session_ids
        .iter()
        .filter_map(|id| parse_canonical_session_id_parts(id).map(|(h, _)| h))
        .collect();
    if bin_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let mut out = HashSet::new();
    for chunk in bin_ids.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT DISTINCT s.session_id, s.id_hash_tail \
             FROM conversation_sessions s \
             WHERE s.session_id IN (",
        );
        let mut sep = qb.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(
            ") AND (EXISTS (SELECT 1 FROM conversation_turns t \
                            WHERE t.session_id = s.session_id AND t.activity_flags != 0) \
                 OR EXISTS (SELECT 1 FROM conversation_sessions c \
                            WHERE c.parent_session_id = s.session_id))",
        );
        for row in qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(AppError::external)?
        {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(AppError::external)?;
            let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(AppError::external)?;
            if let (Ok(head), Ok(tail)) = (
                SessionIdBytes::try_from(sid_vec.as_slice()),
                SessionIdTail::try_from(tail_vec.as_slice()),
            ) {
                out.insert(format_canonical_session_id(
                    ConversationRecordKind::Session,
                    &head,
                    &tail,
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "conversation_cleanup_candidates_tests.rs"]
mod tests;
