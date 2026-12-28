//! Pure unprocessed-session discovery query (moved from legacy `memory_pipeline_query.rs`).

use asset_core::contracts::AppResult;
use chrono::{DateTime, Utc};
use conversations::{ConversationSessionListItem, ConversationSessionListParams};
use std::collections::HashMap;

use crate::service::MemoryService;

/// 单页拉取条数：未处理过滤必须在分页之前完成，因此内部按页扫描。
const UNPROCESSED_SCAN_PAGE_SIZE: usize = 200;
/// 单次扫描的会话上限，防止极端库规模下无限翻页。
const UNPROCESSED_SCAN_CAP: usize = 20_000;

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

    /// 列出仍有未处理轮次（`watermark < turn_count`）的会话。
    ///
    /// 默认按时间正序（ASC，由旧到新）扫描，确保最早积压的会话优先被发现和处理。
    /// 未处理判定发生在分页**之前**：先按基础条件逐页扫描，再用单文件全局水位过滤，
    /// 最后才按 `offset`/`limit` 截断。
    pub async fn list_unprocessed_conversation_sessions(
        &self,
        params: UnprocessedSessionScanParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        let watermarks = self.memory_session_watermark_index().await?;
        let mut collected = Vec::new();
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
            collected.extend(
                page.into_iter()
                    .filter(|item| is_unprocessed(item, &watermarks)),
            );
            if page_len < UNPROCESSED_SCAN_PAGE_SIZE {
                break;
            }
            page_offset += page_len;
        }

        Ok(collected
            .into_iter()
            .skip(params.offset)
            .take(params.limit)
            .collect())
    }
}

fn is_unprocessed(item: &ConversationSessionListItem, watermarks: &HashMap<String, u32>) -> bool {
    if item.turn_count == 0 {
        return false;
    }
    let watermark =
        crate::model::lookup_watermark_in_index(watermarks, &item.session.id).unwrap_or(0);
    watermark < item.turn_count as u32
}
