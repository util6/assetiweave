//! Turn-level, card-level, and adaptive QA formatting helpers for
//! `conversation_records::outline` (#491).

use sqlx::SqlitePool;

use super::{collect_turn_cards, table_names_for_kind};
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::conversations::outline::{
    CardOutline, CardTargetMeta, MatrixView, NeighborhoodCardRow, SessionTurnRow, TurnCardRow,
    TurnOutline,
};
use crate::backend::domain::conversations::{
    available_layer_ids, extract_card_activity, find_layer, strip_prompt_system_shells,
    CardExtractorRegistry, CardRole, ConversationOutline, ConversationRecordKind,
    ConversationSessionDetail, SubagentDispatchAnchor, SESSION_SHORT_ID_BASE_LEN,
    TURN_SHORT_ID_BASE_LEN,
};

pub(super) async fn build_turn_outline(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    detail: ConversationSessionDetail,
    target_turn_id: &str,
    layer: Option<&str>,
) -> AppResult<ConversationOutline> {
    let (sess_table, sess_prefix, turn_table, turn_prefix) = table_names_for_kind(record_kind);
    let sess_short_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
        pool,
        sess_table,
        sess_prefix,
        std::slice::from_ref(&detail.session.id),
        SESSION_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let session_short_id = sess_short_map
        .get(&detail.session.id)
        .cloned()
        .unwrap_or_else(|| crate::backend::domain::conversation_id_fragment(&detail.session.id));

    let layer_spec = if let Some(layer_id) = layer {
        let spec = find_layer(layer_id).ok_or_else(|| {
            AppError::Validation(format!(
                "Unknown layer '{layer_id}'. Available layers: {}",
                available_layer_ids().join(", ")
            ))
        })?;
        Some(spec)
    } else {
        None
    };

    let mut turns_with_details = detail.turns.iter().collect::<Vec<_>>();
    turns_with_details.sort_by_key(|detail| detail.turn.turn_index);
    let total_turns = turns_with_details.len();

    let clean_target = target_turn_id.trim();
    let target_idx = turns_with_details.iter().position(|detail| {
        detail.turn.id == clean_target
            || crate::backend::domain::conversation_id_fragment(&detail.turn.id) == clean_target
    });

    let target_pos = target_idx.ok_or_else(|| {
        AppError::NotFound(format!("turn not found in session: {target_turn_id}"))
    })?;

    let turn_detail = turns_with_details[target_pos];
    let turn = &turn_detail.turn;
    let turn_short_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
        pool,
        turn_table,
        turn_prefix,
        std::slice::from_ref(&turn.id),
        TURN_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let turn_short_id = turn_short_map
        .get(&turn.id)
        .cloned()
        .unwrap_or_else(|| crate::backend::domain::conversation_id_fragment(&turn.id));
    let cards = collect_turn_cards(turn_detail, &turn.id);
    let all_card_ids: Vec<String> = cards.iter().map(|c| c.node_id.clone()).collect();
    let card_short_map =
        crate::backend::store::resolve_unique_card_short_ids_sqlx(pool, &all_card_ids)
            .await
            .unwrap_or_default();
    let registry = CardExtractorRegistry::default();

    let rows: Vec<TurnCardRow> = if let Some(spec) = layer_spec {
        cards
            .into_iter()
            .filter_map(|card| {
                let input = card.as_card_input();
                let role = CardRole::from_card(
                    input.card_kind,
                    input.semantic_role,
                    input.anchor.is_some(),
                );
                let _mode = spec.role_mode(role)?;
                let label = extract_card_activity(&input, spec, &registry)
                    .or_else(|| card.command_label.clone())
                    .or_else(|| card.anchor.as_ref().and_then(|a| a.title.clone()));
                Some((card, label))
            })
            .enumerate()
            .map(|(idx, (card, label))| TurnCardRow {
                order: idx + 1,
                card_id: card_short_map.get(&card.node_id).cloned().unwrap_or_else(|| {
                    crate::backend::domain::conversation_card_id_fragment(&card.node_id)
                }),
                kind: card.node_type,
                label,
                status: card.status,
                chars: card.content_chars,
                child_session_id: card
                    .anchor
                    .as_ref()
                    .and_then(SubagentDispatchAnchor::short_child_session_id),
            })
            .collect()
    } else {
        cards
            .into_iter()
            .enumerate()
            .map(|(idx, card)| TurnCardRow {
                order: idx + 1,
                card_id: card_short_map.get(&card.node_id).cloned().unwrap_or_else(|| {
                    crate::backend::domain::conversation_card_id_fragment(&card.node_id)
                }),
                kind: card.node_type,
                label: card
                    .command_label
                    .or_else(|| card.anchor.as_ref().and_then(|anchor| anchor.title.clone())),
                status: card.status,
                chars: card.content_chars,
                child_session_id: card
                    .anchor
                    .as_ref()
                    .and_then(SubagentDispatchAnchor::short_child_session_id),
            })
            .collect()
    };

    let prompt_text = strip_prompt_system_shells(&resolved_prompt_text(turn));

    Ok(ConversationOutline::Turn(TurnOutline {
        session_id: session_short_id,
        turn_id: turn_short_id,
        turn_index: target_pos + 1,
        total_turns,
        prompt: prompt_text,
        started_at: Some(turn.started_at.clone()),
        cards: MatrixView {
            columns: vec![
                "order".into(),
                "card_id".into(),
                "kind".into(),
                "label".into(),
                "status".into(),
                "chars".into(),
                "child_session_id".into(),
            ],
            rows,
        },
    }))
}

pub(super) async fn build_card_outline(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    detail: ConversationSessionDetail,
    _target_turn_id: &str,
    target_card_id: &str,
) -> AppResult<ConversationOutline> {
    let (sess_table, sess_prefix, turn_table, turn_prefix) = table_names_for_kind(record_kind);
    let sess_short_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
        pool,
        sess_table,
        sess_prefix,
        std::slice::from_ref(&detail.session.id),
        SESSION_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let session_short_id = sess_short_map
        .get(&detail.session.id)
        .cloned()
        .unwrap_or_else(|| crate::backend::domain::conversation_id_fragment(&detail.session.id));
    let clean_card_id = target_card_id.trim();

    let mut turns_with_cards = detail
        .turns
        .iter()
        .map(|detail| (detail, collect_turn_cards(detail, &detail.turn.id)))
        .collect::<Vec<_>>();
    turns_with_cards.sort_by_key(|(detail, _)| detail.turn.turn_index);

    let mut found_location = None;
    'outer: for (turn_idx, (detail, cards)) in turns_with_cards.iter().enumerate() {
        for (card_idx, card) in cards.iter().enumerate() {
            let matches = card.node_id == clean_card_id
                || card.part_id == clean_card_id
                || crate::backend::domain::conversation_id_fragment(&card.node_id) == clean_card_id
                || crate::backend::domain::conversation_id_fragment(&card.part_id) == clean_card_id;
            if matches {
                found_location = Some((turn_idx, card_idx, (*detail).clone(), cards.clone()));
                break 'outer;
            }
        }
    }

    let (turn_pos, card_pos, turn_detail, cards) = found_location.ok_or_else(|| {
        AppError::NotFound(format!("card not found in session: {target_card_id}"))
    })?;
    let turn = &turn_detail.turn;
    let turn_short_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
        pool,
        turn_table,
        turn_prefix,
        std::slice::from_ref(&turn.id),
        TURN_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let turn_short_id = turn_short_map
        .get(&turn.id)
        .cloned()
        .unwrap_or_else(|| crate::backend::domain::conversation_id_fragment(&turn.id));

    let start_idx = card_pos.saturating_sub(1);
    let end_idx = (card_pos + 2).min(cards.len());
    let neighborhood_ids: Vec<String> = cards[start_idx..end_idx]
        .iter()
        .map(|node| node.node_id.clone())
        .collect();
    let card_short_map =
        crate::backend::store::resolve_unique_card_short_ids_sqlx(pool, &neighborhood_ids)
            .await
            .unwrap_or_default();

    let target_node = &cards[card_pos];
    let target_meta = CardTargetMeta {
        card_id: card_short_map
            .get(&target_node.node_id)
            .cloned()
            .unwrap_or_else(|| {
                crate::backend::domain::conversation_card_id_fragment(&target_node.node_id)
            }),
        order: card_pos + 1,
        kind: target_node.node_type.clone(),
        label: target_node.command_label.clone(),
        status: target_node.status.clone(),
        chars: target_node.content_chars,
    };

    let neighbor_rows: Vec<NeighborhoodCardRow> = cards[start_idx..end_idx]
        .iter()
        .enumerate()
        .map(|(offset, node)| {
            let actual_order = start_idx + offset + 1;
            let is_target = actual_order == card_pos + 1;
            NeighborhoodCardRow {
                order: actual_order,
                card_id: card_short_map.get(&node.node_id).cloned().unwrap_or_else(|| {
                    crate::backend::domain::conversation_card_id_fragment(&node.node_id)
                }),
                kind: node.node_type.clone(),
                label: node.command_label.clone(),
                is_target,
            }
        })
        .collect();

    let prompt_text = strip_prompt_system_shells(&resolved_prompt_text(turn));

    Ok(ConversationOutline::Card(CardOutline {
        session_id: session_short_id,
        turn_id: turn_short_id,
        turn_index: turn_pos + 1,
        turn_prompt: prompt_text,
        target: target_meta,
        neighborhood: MatrixView {
            columns: vec![
                "order".into(),
                "card_id".into(),
                "kind".into(),
                "label".into(),
                "is_target".into(),
            ],
            rows: neighbor_rows,
        },
    }))
}

/// Truncates an answer for adaptive 48 KiB outline budgets (#491), attaching
/// `answer_card_id` (12-char) and `detail_chars` so callers can selectively
/// drill down without dumping the full process layer.
pub fn truncate_answer_adaptive(
    text: &str,
    budget_chars: usize,
    answer_card_id: Option<&str>,
    detail_chars: usize,
) -> String {
    let char_count = text.chars().count();
    if char_count <= budget_chars {
        return text.to_string();
    }
    let head_len = (budget_chars * 2) / 5;
    let tail_len = budget_chars.saturating_sub(head_len);
    let head: String = text.chars().take(head_len).collect();
    let omitted = char_count - budget_chars;
    let tail: String = text.chars().skip(char_count - tail_len).collect();
    match answer_card_id.filter(|id| !id.is_empty()) {
        Some(cid) => format!(
            "{head}... [省略 {omitted} 字 | answer_card_id={cid} | detail_chars={detail_chars}] ...{tail}"
        ),
        None => format!("{head}... [省略 {omitted} 字 | detail_chars={detail_chars}] ...{tail}"),
    }
}

/// Legacy fixed 500-char answer summary helper (kept for compatibility callers).
pub fn truncate_answer_summary(text: &str) -> String {
    let char_count = text.chars().count();
    if char_count <= 500 {
        return text.to_string();
    }
    let head: String = text.chars().take(200).collect();
    let omitted = char_count - 500;
    let tail: String = text.chars().skip(char_count - 300).collect();
    format!("{head}... [省略 {omitted} 字] ...{tail}")
}

/// Degrades session outline answers within an outline to QA digest format.
pub fn degrade_outline_to_answer_summary(outline: &mut ConversationOutline) {
    if let ConversationOutline::Session(session_outline) = outline {
        for row in &mut session_outline.turns.rows {
            if let SessionTurnRow::Summary {
                answer: Some(ans), ..
            }
            | SessionTurnRow::Full {
                answer: Some(ans), ..
            } = row
            {
                *ans = truncate_answer_summary(ans);
            }
        }
    }
}

/// 轮次标题的兜底文案：优先 Prompt 原文，其次轮次标题，最后回落到 `Prompt`。
pub(super) fn resolved_prompt_text(turn: &crate::backend::domain::ConversationTurn) -> String {
    if !turn.prompt.trim().is_empty() {
        turn.prompt.clone()
    } else if let Some(ref title) = turn.title {
        title.clone()
    } else {
        "Prompt".to_string()
    }
}
