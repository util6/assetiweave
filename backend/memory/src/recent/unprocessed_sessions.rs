//! Pure unprocessed-session discovery query (moved from legacy `memory_pipeline_query.rs`).

use std::collections::{BTreeSet, HashMap};

use asset_core::contracts::AppResult;
use asset_core::runtime::app_settings::BackendSettings;
use chrono::{DateTime, Utc};
use conversations::{ConversationSessionListItem, ConversationSessionListParams};

use crate::model::{is_worktree_like_path, project_path_to_slug, WorktreeFolder};
use crate::service::MemoryService;

/// 单页拉取条数：未处理过滤必须在分页之前完成，因此内部按页扫描。
const UNPROCESSED_SCAN_PAGE_SIZE: usize = 200;
/// 单次扫描的会话上限，防止极端库规模下无限翻页。
pub(crate) const UNPROCESSED_SCAN_CAP: usize = 20_000;

/// 内部记忆/运行时工作区目录段（精确段匹配，绝不宽泛拦截包含 `memory` 的普通用户项目）。
const INTERNAL_MEMORY_OR_RUNTIME_SEGMENTS: [&str; 18] = [
    "/.assetiweave/memories/",
    "/.assetiweave/memory/",
    "@config/assetiweave/memory/",
    "@config/assetiweave/memories/",
    "/application support/assetiweave/memory/",
    "/application support/assetiweave/memories/",
    "/.codex/memories/",
    "/.assetiweave/agent-runs/",
    "/.assetiweave/agent-executions/",
    "/.assetiweave/execution-scratch/",
    "/agent-executions/",
    "/agent-runs/",
    "/agent-runtimes/",
    "/smoke_workspace/",
    "/.system_generated/",
    "/test-scratch/",
    "/execution-scratch/",
    "/assetiweave-probe/",
];

const PROBE_DIR_SEGMENT: &str = "/probe/";

/// 判断路径是否落在内部 Memory 或运行时执行工作区中（容忍历史误标 `user_visible = 1` 的会话）。
pub fn is_internal_memory_or_runtime_path(project_path: Option<&str>) -> bool {
    let Some(raw) = project_path else {
        return false;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let normalized = trimmed.replace('\\', "/").to_ascii_lowercase();
    let padded = format!("{}/", normalized.trim_end_matches('/'));
    if INTERNAL_MEMORY_OR_RUNTIME_SEGMENTS
        .iter()
        .any(|segment| padded.contains(segment))
    {
        return true;
    }
    padded
        .find(PROBE_DIR_SEGMENT)
        .is_some_and(|index| index + PROBE_DIR_SEGMENT.len() < padded.len())
}

/// 检查设置排除列表是否命中会话（同时兼容完整 `session_id` 与 8 位短 ID）。
pub(crate) fn is_session_excluded_by_settings(
    settings: &BackendSettings,
    session_id: &str,
) -> bool {
    if settings.is_session_excluded(session_id) {
        return true;
    }
    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(session_id);
    if short_id.is_empty() {
        return false;
    }
    settings
        .memory
        .excluded_session_ids
        .iter()
        .any(|entry| entry.trim().eq_ignore_ascii_case(&short_id))
}

/// 未处理会话发现参数。
#[derive(Debug, Clone, Default)]
pub struct UnprocessedSessionScanParams {
    /// 基础过滤条件（适配器 / 来源 / 查询 / 项目 / 时间窗口）。
    pub list: ConversationSessionListParams,
    /// 过滤完成后返回的条数。
    pub limit: usize,
    /// 过滤完成后再跳过的条数（用于翻页）。
    pub offset: usize,
}

/// 经过脏会话/排除项过滤并完成 worktree 确定性折叠后的未处理候选会话。
#[derive(Debug, Clone)]
pub struct UnprocessedMemoryCandidate {
    pub item: ConversationSessionListItem,
    pub current_watermark: u32,
    pub canonical_project_path: Option<String>,
    pub canonical_project_slug: String,
}

impl MemoryService {
    /// 检查当前是否存在待处理的 Memory 会话（只要存在未处理轮次的会话即返回 true）。
    pub async fn has_pending_memory_work(&self, _now: DateTime<Utc>) -> AppResult<bool> {
        let sessions = self
            .list_unprocessed_conversation_sessions(UnprocessedSessionScanParams {
                limit: 1,
                offset: 0,
                ..Default::default()
            })
            .await?;
        Ok(!sessions.is_empty())
    }

    /// 列出过滤并折叠后的结构化未处理候选会话（零 LLM、零写盘）。
    pub async fn list_unprocessed_memory_candidates(
        &self,
        params: UnprocessedSessionScanParams,
    ) -> AppResult<Vec<UnprocessedMemoryCandidate>> {
        if params.limit == 0 {
            return Ok(Vec::new());
        }
        let watermarks = self.memory_session_watermark_index().await?;
        let settings = self.backend_settings().ok();
        let mut collected: Vec<(ConversationSessionListItem, u32)> = Vec::new();
        let mut scanned = 0usize;
        let mut page_offset = 0usize;

        while scanned < UNPROCESSED_SCAN_CAP && collected.len() < params.offset + params.limit {
            let mut page_params = params.list.clone();
            page_params.order_asc = true;
            page_params.limit = Some(UNPROCESSED_SCAN_PAGE_SIZE);
            page_params.offset = Some(page_offset);
            let page = self
                .conversations
                .list_conversation_sessions(page_params)
                .await?;
            let page_len = page.len();
            scanned += page_len;
            for item in page {
                if should_skip_memory_session(&item, settings.as_ref()) {
                    continue;
                }
                if let Some(current_watermark) = unprocessed_watermark(&item, &watermarks) {
                    collected.push((item, current_watermark));
                }
            }
            if page_len < UNPROCESSED_SCAN_PAGE_SIZE {
                break;
            }
            page_offset += page_len;
        }

        let sliced: Vec<(ConversationSessionListItem, u32)> = collected
            .into_iter()
            .skip(params.offset)
            .take(params.limit)
            .collect();
        let known_paths = self.collect_known_project_paths(&sliced).await;
        let mut folder = WorktreeFolder::new(&known_paths);

        Ok(sliced
            .into_iter()
            .map(|(item, current_watermark)| {
                let raw_path = item
                    .session
                    .project_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let canonical_project_path = raw_path
                    .map(|p| folder.resolve(p))
                    .filter(|p| !p.trim().is_empty());
                let canonical_project_slug = canonical_project_path
                    .as_deref()
                    .map(project_path_to_slug)
                    .unwrap_or_else(|| "unspecified".to_string());
                UnprocessedMemoryCandidate {
                    item,
                    current_watermark,
                    canonical_project_path,
                    canonical_project_slug,
                }
            })
            .collect())
    }

    /// 列出仍有未处理轮次（`watermark < turn_count`）的会话。
    ///
    /// 默认按时间正序（ASC，由旧到新）扫描，确保最早积压的会话优先被发现和处理。
    /// 未处理判定发生在分页**之前**：先按基础条件逐页扫描，再用单文件全局水位与排除项过滤，
    /// 最后才按 `offset`/`limit` 截断。
    pub async fn list_unprocessed_conversation_sessions(
        &self,
        params: UnprocessedSessionScanParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        Ok(self
            .list_unprocessed_memory_candidates(params)
            .await?
            .into_iter()
            .map(|candidate| candidate.item)
            .collect())
    }

    async fn collect_known_project_paths(
        &self,
        candidates: &[(ConversationSessionListItem, u32)],
    ) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        let mut push_if_repo = |raw: &str| {
            let trimmed = raw.trim();
            if trimmed.is_empty()
                || is_worktree_like_path(trimmed)
                || is_internal_memory_or_runtime_path(Some(trimmed))
            {
                return;
            }
            let key = trimmed
                .replace('\\', "/")
                .trim_end_matches('/')
                .to_ascii_lowercase();
            if seen.insert(key) {
                out.push(trimmed.to_string());
            }
        };

        if let Ok(roots) = self.source_roots.list_registered_repo_roots().await {
            for root in roots {
                push_if_repo(&root);
            }
        }
        if let Ok(db_paths) = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT project_path FROM conversation_sessions \
             WHERE user_visible = 1 AND project_path IS NOT NULL AND project_path != ''",
        )
        .fetch_all(self.kernel.read_pool())
        .await
        {
            for path in db_paths {
                push_if_repo(&path);
            }
        }
        for (item, _) in candidates {
            if let Some(ref path) = item.session.project_path {
                push_if_repo(path);
            }
        }
        out
    }
}

fn should_skip_memory_session(
    item: &ConversationSessionListItem,
    settings: Option<&BackendSettings>,
) -> bool {
    if !item.session.user_visible {
        return true;
    }
    if item.session.execution_origin.starts_with("internal_") {
        return true;
    }
    if is_internal_memory_or_runtime_path(item.session.project_path.as_deref()) {
        return true;
    }
    if let Some(settings) = settings {
        if settings.is_source_excluded(&item.session.source_id) {
            return true;
        }
        if is_session_excluded_by_settings(settings, &item.session.id) {
            return true;
        }
    }
    false
}

fn unprocessed_watermark(
    item: &ConversationSessionListItem,
    watermarks: &HashMap<String, u32>,
) -> Option<u32> {
    if item.turn_count == 0 {
        return None;
    }
    let watermark =
        crate::model::lookup_watermark_in_index(watermarks, &item.session.id).unwrap_or(0);
    (watermark < item.turn_count as u32).then_some(watermark)
}

#[cfg(test)]
#[path = "unprocessed_sessions_tests.rs"]
mod tests;
