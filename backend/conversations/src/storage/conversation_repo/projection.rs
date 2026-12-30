use crate::model::projection::project_conversation_content_nodes;
use crate::model::projection::ConversationCard;
use crate::model::projection::ConversationContentNodeCandidate;
use crate::model::ConversationBlockLocator;
use crate::model::ConversationCardKindDefinition;
use crate::model::ConversationCardRenderer;
use crate::model::ConversationContentNode;
use crate::model::ConversationPart;
use crate::model::ConversationRecordKind;
use crate::model::ConversationTurn;
use crate::model::ConversationTurnDetail;
use asset_core::db::codec::decode_json;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::AssertSqlSafe;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

pub async fn update_conversation_part_translation_sqlx(
    pool: &SqlitePool,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<()> {
    crate::translation::translations::update_part_translation_sqlx(
        pool,
        ConversationRecordKind::Session,
        part_id,
        translated_text,
    )
    .await
}

/// 由内存中的动态分组即时派生轮次详情：主轮次在前，历史伪轮次的 parts 折叠进同一详情。
pub(crate) fn build_turn_details_from_groups(
    groups: Vec<crate::model::FoldedTurnGroup<ConversationTurn>>,
    mut parts_by_turn: BTreeMap<String, Vec<ConversationPart>>,
    adapter_id: &str,
    card_kinds: &[ConversationCardKindDefinition],
) -> StoreResult<Vec<ConversationTurnDetail>> {
    let mut details = Vec::with_capacity(groups.len());
    for group in groups {
        let mut turn_orders = BTreeMap::new();
        let mut parts = Vec::new();
        let member_ids = group
            .iter_turns()
            .map(|turn| turn.id.clone())
            .collect::<Vec<_>>();
        for (turn_order, turn_id) in member_ids.iter().enumerate() {
            turn_orders.insert(turn_id.clone(), turn_order as i64);
            parts.extend(parts_by_turn.remove(turn_id).unwrap_or_default());
        }
        let projected_content_nodes =
            project_turn_content_nodes(&turn_orders, &parts, adapter_id, card_kinds)?;
        details.push(ConversationTurnDetail {
            turn: group.turn,
            parts,
            projected_content_nodes,
            resolved_skill_mentions: Vec::new(),
        });
    }
    Ok(details)
}

pub(super) async fn load_conversation_turn_details_for_session_sqlx(
    pool: &SqlitePool,
    session_id: &str,
) -> StoreResult<Vec<ConversationTurnDetail>> {
    use crate::storage::three_tier::{
        load_session_turns_hydrated_sqlx, resolve_session_row_by_canonical_id,
    };
    let (sid_bytes, _tail, session) =
        resolve_session_row_by_canonical_id(pool, ConversationRecordKind::Session, session_id)
            .await?
            .ok_or_else(|| {
                StoreError::NotFound(format!("conversation session not found: {session_id}"))
            })?;
    load_session_turns_hydrated_sqlx(
        pool,
        ConversationRecordKind::Session,
        &sid_bytes,
        &session.id,
    )
    .await
}

pub(super) async fn load_conversation_card_projection_context_for_record_sqlx(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<(String, Vec<ConversationCardKindDefinition>)> {
    let tables = record_kind.tables();
    let (sid_bytes, _) = crate::model::id::parse_canonical_session_id_parts(session_id)
        .ok_or_else(|| StoreError::NotFound(format!("invalid session id: {session_id}")))?;
    let adapter_id = sqlx::query_scalar::<_, String>(AssertSqlSafe(format!(
        "SELECT adapter_id FROM {} WHERE session_id = ?1",
        tables.sessions
    )))
    .bind(sid_bytes.as_slice())
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)?;
    let card_kinds_json = sqlx::query_scalar::<_, String>(
        "SELECT card_kinds_json FROM conversation_adapters WHERE id = ?1",
    )
    .bind(&adapter_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?
    .unwrap_or_else(|| "[]".to_string());
    Ok((adapter_id, decode_json(card_kinds_json)?))
}

pub(super) fn conversation_prompt_block_locator(
    record_kind: ConversationRecordKind,
    session_id: &str,
    turn: &ConversationTurn,
) -> ConversationBlockLocator {
    ConversationBlockLocator {
        record_kind: conversation_record_kind_label(record_kind).to_string(),
        session_id: session_id.to_string(),
        turn_id: turn.id.clone(),
        block_id: format!("{}-prompt", turn.id),
        part_id: None,
        kind: "prompt".to_string(),
        label: None,
        semantic_role: None,
        renderer: ConversationCardRenderer::Plain,
        role: crate::model::ConversationPartRole::User,
        content_length: turn.prompt.chars().count(),
        language: None,
        cwd: None,
        status: None,
        exit_code: None,
    }
}

pub(crate) fn conversation_card_block_locator(
    record_kind: ConversationRecordKind,
    session_id: &str,
    part: &ConversationPart,
    card: &ConversationCard,
) -> ConversationBlockLocator {
    ConversationBlockLocator {
        record_kind: conversation_record_kind_label(record_kind).to_string(),
        session_id: session_id.to_string(),
        turn_id: part.turn_id.clone(),
        block_id: card.node_id.clone(),
        part_id: Some(part.id.clone()),
        kind: card.kind.clone(),
        label: part.command_label.clone(),
        semantic_role: card.semantic_role.clone().or_else(|| {
            card.kind
                .rsplit_once('.')
                .map(|(_, value)| value.to_string())
        }),
        renderer: card.renderer,
        role: card.role,
        content_length: card.body.chars().count(),
        language: card.language.clone(),
        cwd: card.cwd.clone(),
        status: card.status.clone(),
        exit_code: card.exit_code,
    }
}

pub fn conversation_part_id_for_block_id(block_id: &str) -> &str {
    block_id
        .rsplit_once("-node-")
        .filter(|(_, order)| !order.is_empty() && order.chars().all(|value| value.is_ascii_digit()))
        .map(|(part_id, _)| part_id)
        .unwrap_or(block_id)
}

pub(super) fn conversation_record_kind_label(record_kind: ConversationRecordKind) -> &'static str {
    match record_kind {
        ConversationRecordKind::Session => "session",
        ConversationRecordKind::Web => "web",
    }
}

pub fn project_turn_content_nodes(
    turn_orders: &BTreeMap<String, i64>,
    parts: &[ConversationPart],
    adapter_id: &str,
    card_kinds: &[ConversationCardKindDefinition],
) -> StoreResult<Vec<ConversationContentNode>> {
    project_conversation_content_nodes(turn_orders, parts, |part| {
        crate::model::projection::project_conversation_content_cards(part, adapter_id, card_kinds)
            .map(|cards| {
                cards
                    .into_iter()
                    .map(ConversationContentNodeCandidate::from)
                    .collect()
            })
    })
    .map_err(|err| StoreError::Validation(err.to_string()))
}
