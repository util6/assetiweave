use super::*;
use crate::model::ConversationRecordKind;
use crate::model::ConversationTurnDetail;
use crate::storage::three_tier::{load_single_turn_detail_sqlx, resolve_turn_id_by_key_sqlx};
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::SqlitePool;

pub async fn list_conversation_turn_details_sqlx(
    pool: &SqlitePool,
    session_id: &str,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationTurnDetail>> {
    let needle = normalize_query(query);
    let details = load_conversation_turn_details_for_session_sqlx(pool, session_id).await?;
    Ok(details
        .into_iter()
        .filter(|detail| {
            needle.as_ref().is_none_or(|needle| {
                std::iter::once(detail.turn.title.clone().unwrap_or_default())
                    .chain(std::iter::once(detail.turn.prompt.clone()))
                    .chain(
                        detail
                            .projected_content_nodes
                            .iter()
                            .map(|node| node.content.clone()),
                    )
                    .collect::<Vec<_>>()
                    .join("\n")
                    .to_lowercase()
                    .contains(needle)
            })
        })
        .skip(offset)
        .take(limit)
        .collect())
}

/// 单轮次详情：走 `idx_*_turns_id_key` 精准定位并仅解压目标轮冷文档 (#492)。
pub async fn load_conversation_turn_detail_sqlx(
    pool: &SqlitePool,
    turn_id: &str,
) -> StoreResult<ConversationTurnDetail> {
    let candidates = turn_lookup_candidates(turn_id);

    for kind in [ConversationRecordKind::Session, ConversationRecordKind::Web] {
        for candidate in &candidates {
            if let Some((sid_bytes, canonical_sid, turn_index)) =
                resolve_turn_id_by_key_sqlx(pool, kind, candidate).await?
            {
                return load_single_turn_detail_sqlx(
                    pool,
                    kind,
                    &sid_bytes,
                    &canonical_sid,
                    turn_index,
                )
                .await;
            }
        }
    }

    Err(StoreError::NotFound(format!(
        "conversation turn not found: {turn_id}"
    )))
}

/// 轮次定位候选：新契约直接给 `turn_id`；历史书签可能仍携带旧 `-question-` 标识。
fn turn_lookup_candidates(turn_id: &str) -> Vec<String> {
    let mut candidates = vec![turn_id.to_string()];
    if let Some(suffix) = turn_id.strip_prefix("conversation-question-") {
        candidates.push(format!("conversation-turn-{suffix}"));
    }
    if let Some(suffix) = turn_id.strip_prefix("web-record-question-") {
        candidates.push(format!("web-record-turn-{suffix}"));
    }
    candidates
}
