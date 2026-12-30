use super::*;
use crate::model::ConversationBlockDetail;
use crate::model::ConversationBlockLocator;
use crate::model::ConversationRecordKind;
use crate::model::ConversationTurn;
use crate::storage::three_tier::{
    decode_turn_qa_row, load_single_card_detail_sqlx, resolve_turn_id_by_key_sqlx, ThreeTierTables,
};
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::AssertSqlSafe;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

pub async fn list_conversation_block_locators_sqlx(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    turn_id: &str,
) -> StoreResult<Vec<ConversationBlockLocator>> {
    let detail = load_conversation_turn_detail_sqlx(pool, turn_id).await?;
    let (adapter_id, card_kinds) = load_conversation_card_projection_context_for_record_sqlx(
        pool,
        record_kind,
        &detail.turn.session_id,
    )
    .await?;

    let cards = detail
        .parts
        .iter()
        .try_fold(Vec::new(), |mut projected, part| {
            projected.extend(
                crate::model::projection::project_conversation_content_cards(
                    part,
                    &adapter_id,
                    &card_kinds,
                )
                .map_err(|err| StoreError::Validation(err.to_string()))?,
            );
            Ok::<_, StoreError>(projected)
        })?;
    let parts_by_id = detail
        .parts
        .iter()
        .map(|part| (part.id.as_str(), part))
        .collect::<BTreeMap<_, _>>();

    let mut locators = Vec::with_capacity(1 + cards.len());
    locators.push(conversation_prompt_block_locator(
        record_kind,
        &detail.turn.session_id,
        &detail.turn,
    ));
    for card in &cards {
        if let Some(part) = parts_by_id.get(card.part_id.as_str()) {
            locators.push(conversation_card_block_locator(
                record_kind,
                &detail.turn.session_id,
                part,
                card,
            ));
        }
    }
    Ok(locators)
}

pub async fn load_conversation_block_detail_sqlx(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    block_id: &str,
) -> StoreResult<ConversationBlockDetail> {
    // 新产出块 ID 统一为 `{turn_id}-prompt`，历史引用仍可能携带 `-question` 后缀。
    // Prompt 读取仅需温 QA 表，完全零冷文档解压 (#492)。
    if let Some(turn_id) = block_id
        .strip_suffix("-prompt")
        .or_else(|| block_id.strip_suffix("-question"))
    {
        let resolved_turn_id = resolve_conversation_turn_id_prefix_sqlx(pool, turn_id)
            .await
            .unwrap_or_else(|_| turn_id.to_string());
        let tables = ThreeTierTables::for_kind(record_kind);
        let (sid_bytes, canonical_sid, turn_index) =
            resolve_turn_id_by_key_sqlx(pool, record_kind, &resolved_turn_id)
                .await?
                .ok_or_else(|| {
                    StoreError::NotFound(format!("conversation turn not found: {turn_id}"))
                })?;
        let qa_sql = format!(
            "SELECT codec, qa_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
            tables.qa
        );
        let qa_row = sqlx::query(AssertSqlSafe(qa_sql))
            .bind(sid_bytes.as_slice())
            .bind(turn_index)
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?
            .ok_or_else(|| {
                StoreError::NotFound(format!("conversation turn QA not found: {turn_id}"))
            })?;
        let qa = decode_turn_qa_row(&qa_row)?;
        let turn_stub = ConversationTurn {
            id: resolved_turn_id,
            session_id: canonical_sid.clone(),
            turn_index,
            prompt: qa.p.clone(),
            title: None,
            started_at: String::new(),
            ended_at: None,
            imported_at: String::new(),
            model: None,
            process: None,
            response: None,
            turn_kind: None,
            agent_role: None,
            parent_turn_id: None,
            usage: None,
            prompt_kind: None,
            prompt_tag: None,
        };
        let locator = conversation_prompt_block_locator(record_kind, &canonical_sid, &turn_stub);
        return Ok(ConversationBlockDetail {
            locator,
            content: qa.p,
            translated_content: None,
        });
    }

    let raw_part_id = conversation_part_id_for_block_id(block_id);
    let resolved_part_id = match resolve_conversation_part_id_prefix_sqlx(pool, raw_part_id).await {
        Ok(id) => id,
        Err(e @ StoreError::AmbiguousId { .. }) => return Err(e),
        Err(StoreError::Conflict(e)) => return Err(StoreError::Conflict(e)),
        Err(_) => raw_part_id.to_string(),
    };

    if let Some(detail) =
        load_single_card_detail_sqlx(pool, record_kind, &resolved_part_id, block_id).await?
    {
        return Ok(detail);
    }

    // Fallback check on the sibling table if the caller did not pin record_kind strictly.
    let sibling_kind = match record_kind {
        ConversationRecordKind::Session => ConversationRecordKind::Web,
        ConversationRecordKind::Web => ConversationRecordKind::Session,
    };
    if let Some(detail) =
        load_single_card_detail_sqlx(pool, sibling_kind, &resolved_part_id, block_id).await?
    {
        return Ok(detail);
    }

    // Verify no stale reference errors hide behind missing session row.
    let _ = sqlx::query(AssertSqlSafe(format!(
        "SELECT 1 FROM {} LIMIT 0",
        ThreeTierTables::for_kind(record_kind).part_index
    )))
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?;

    Err(StoreError::external(format!(
        "conversation content block not found: {block_id}"
    )))
}
