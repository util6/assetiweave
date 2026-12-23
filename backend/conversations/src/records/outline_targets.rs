//! Turn-level, card-level, and adaptive QA formatting helpers for
//! `conversation_records::outline` (#491).

use sqlx::SqlitePool;

use super::{
    collect_turn_cards, table_names_for_kind, ADAPTIVE_ANSWER_MAX_CHARS, ADAPTIVE_ANSWER_MIN_CHARS,
    OUTLINE_QA_SESSION_BUDGET_BYTES,
};
use crate::model::outline::{
    CardOutline, CardTargetMeta, ConversationOutlineDetailLevel, MatrixView, NeighborhoodCardRow,
    SessionOutline, SessionTurnFacts, SessionTurnRow, TurnCardRow, TurnOutline,
};
use crate::model::{
    available_layer_ids, extract_card_activity, find_layer, strip_prompt_system_shells, AnswerMode,
    CardExtractorRegistry, CardRole, ConversationOutline, ConversationRecordKind,
    ConversationSessionDetail, SubagentDispatchAnchor, SubagentSessionLink,
    SESSION_SHORT_ID_BASE_LEN, TURN_SHORT_ID_BASE_LEN,
};
use asset_core::contracts::{AppError, AppResult};

/// L1 zero-cold-doc session outline path (#492): reads ONLY hot `*_sessions` +
/// `*_turns` + warm `*_turn_qa` (never opens or decompresses `*_turn_docs`).
pub(super) async fn build_session_outline_qa_only(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    session_id: &str,
    detail_level: ConversationOutlineDetailLevel,
    layer_spec: Option<&'static crate::model::LayerSpec>,
) -> AppResult<ConversationOutline> {
    let tables = crate::storage::three_tier::ThreeTierTables::for_kind(record_kind);
    let (session, qa_turns) =
        crate::storage::three_tier::load_session_outline_qa_sqlx(pool, record_kind, session_id)
            .await
            .map_err(AppError::from)?;
    let (sess_table, sess_prefix, turn_table, turn_prefix) = table_names_for_kind(record_kind);
    let sess_short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
        pool,
        sess_table,
        sess_prefix,
        std::slice::from_ref(&session.id),
        SESSION_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let session_short_id = sess_short_map.get(&session.id).cloned().unwrap_or_else(|| {
        asset_core::contracts::id_fragment::conversation_id_fragment(&session.id)
    });
    let turn_ids: Vec<String> = qa_turns
        .iter()
        .map(|t| t.canonical_turn_id.clone())
        .collect();
    let turn_short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
        pool,
        turn_table,
        turn_prefix,
        &turn_ids,
        TURN_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let link = SubagentSessionLink::from_session(
        &session.execution_origin,
        session.execution_purpose.as_deref(),
    );
    let is_digest_layer = layer_spec.is_some_and(|spec| spec.answer_mode == AnswerMode::Digest);

    struct QaPendingTurn {
        turn_index: i64,
        turn_id: String,
        prompt: String,
        raw_answer: Option<String>,
        answer_card_full_id: Option<String>,
        detail_chars: usize,
        started_at: Option<String>,
    }

    let mut pending: Vec<QaPendingTurn> = qa_turns
        .into_iter()
        .map(|t| {
            let prompt_base = if !t.prompt.trim().is_empty() {
                t.prompt
            } else if let Some(ref title) = t.title {
                title.clone()
            } else {
                "Prompt".to_string()
            };
            let prompt = strip_prompt_system_shells(&prompt_base);
            let answer_card_full_id =
                is_digest_layer
                    .then_some(t.answer_part_idx)
                    .flatten()
                    .map(|ans_idx| {
                        crate::model::id::derive_part_id(
                            tables.part_id_prefix,
                            &t.canonical_turn_id,
                            ans_idx,
                        )
                    });
            let short_turn_id = turn_short_map
                .get(&t.canonical_turn_id)
                .cloned()
                .unwrap_or_else(|| {
                    asset_core::contracts::id_fragment::conversation_id_fragment(
                        &t.canonical_turn_id,
                    )
                });
            QaPendingTurn {
                turn_index: t.turn_index,
                turn_id: short_turn_id,
                prompt,
                raw_answer: t.response,
                answer_card_full_id,
                detail_chars: t.detail_chars,
                started_at: Some(t.started_at),
            }
        })
        .collect();
    pending.sort_by_key(|t| t.turn_index);

    let adaptive_answer_budget_chars = if is_digest_layer {
        let total_prompt_bytes: usize = pending.iter().map(|t| t.prompt.len()).sum();
        let total_answer_bytes: usize = pending
            .iter()
            .map(|t| t.raw_answer.as_deref().map_or(0, str::len))
            .sum();
        if total_prompt_bytes + total_answer_bytes <= OUTLINE_QA_SESSION_BUDGET_BYTES {
            None
        } else {
            let answer_turns = pending
                .iter()
                .filter(|t| t.raw_answer.as_deref().is_some_and(|a| !a.is_empty()))
                .count()
                .max(1);
            let remaining = OUTLINE_QA_SESSION_BUDGET_BYTES.saturating_sub(total_prompt_bytes);
            Some(
                (remaining / answer_turns / 2)
                    .clamp(ADAPTIVE_ANSWER_MIN_CHARS, ADAPTIVE_ANSWER_MAX_CHARS),
            )
        }
    } else {
        None
    };

    let card_short_map = if let Some(budget_chars) = adaptive_answer_budget_chars {
        let needed_ids: Vec<String> = pending
            .iter()
            .filter(|t| {
                t.raw_answer
                    .as_deref()
                    .is_some_and(|a| a.chars().count() > budget_chars)
            })
            .filter_map(|t| t.answer_card_full_id.clone())
            .collect();
        crate::storage::resolve_unique_card_short_ids_sqlx(pool, &needed_ids)
            .await
            .unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };

    let all_turns: Vec<SessionTurnFacts> = pending
        .into_iter()
        .map(|item| {
            let answer = if let Some(spec) = layer_spec {
                match spec.answer_mode {
                    AnswerMode::None => None,
                    AnswerMode::Digest => match adaptive_answer_budget_chars {
                        None => item.raw_answer,
                        Some(budget_chars) => item.raw_answer.map(|ans| {
                            let short_card = item.answer_card_full_id.as_deref().map(|full| {
                                card_short_map.get(full).cloned().unwrap_or_else(|| {
                                    asset_core::contracts::id_fragment::conversation_card_id_fragment(
                                        full,
                                    )
                                })
                            });
                            truncate_answer_adaptive(
                                &ans,
                                budget_chars,
                                short_card.as_deref(),
                                item.detail_chars,
                            )
                        }),
                    },
                    AnswerMode::Full => item.raw_answer,
                }
            } else {
                item.raw_answer
            };
            SessionTurnFacts {
                turn_id: item.turn_id,
                prompt: item.prompt,
                activities: Vec::new(),
                cards: 0,
                answer,
                started_at: item.started_at,
            }
        })
        .collect();

    let total_turns = all_turns.len();
    let (columns, rows) = if let Some(spec) = layer_spec {
        let cols = spec.columns();
        let r = all_turns
            .into_iter()
            .enumerate()
            .map(|(index, facts)| SessionTurnRow::from_facts_and_layer(spec, index + 1, facts))
            .collect();
        (cols, r)
    } else {
        let cols = SessionTurnRow::columns(detail_level);
        let r = all_turns
            .into_iter()
            .enumerate()
            .map(|(index, facts)| SessionTurnRow::from_facts(detail_level, index + 1, facts))
            .collect();
        (cols, r)
    };

    Ok(ConversationOutline::Session(SessionOutline {
        session_id: session_short_id,
        source_id: session.source_id,
        total_turns,
        created_at: session.started_at,
        parent_session_id: link
            .as_ref()
            .map(SubagentSessionLink::short_parent_session_id),
        agent_role: link.as_ref().and_then(|link| link.agent_role.clone()),
        turns: MatrixView { columns, rows },
    }))
}

pub(super) async fn build_turn_outline(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    detail: ConversationSessionDetail,
    target_turn_id: &str,
    layer: Option<&str>,
    known_total_turns: Option<usize>,
) -> AppResult<ConversationOutline> {
    let (sess_table, sess_prefix, turn_table, turn_prefix) = table_names_for_kind(record_kind);
    let sess_short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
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
        .unwrap_or_else(|| {
            asset_core::contracts::id_fragment::conversation_id_fragment(&detail.session.id)
        });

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
    let total_turns = known_total_turns.unwrap_or(turns_with_details.len());

    let clean_target = target_turn_id.trim();
    let target_idx = turns_with_details.iter().position(|detail| {
        detail.turn.id == clean_target
            || asset_core::contracts::id_fragment::conversation_id_fragment(&detail.turn.id)
                == clean_target
    });

    let target_pos = target_idx.ok_or_else(|| {
        AppError::NotFound(format!("turn not found in session: {target_turn_id}"))
    })?;

    let turn_detail = turns_with_details[target_pos];
    let turn = &turn_detail.turn;
    let turn_short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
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
        .unwrap_or_else(|| asset_core::contracts::id_fragment::conversation_id_fragment(&turn.id));
    let cards = collect_turn_cards(turn_detail, &turn.id);
    let all_card_ids: Vec<String> = cards.iter().map(|c| c.node_id.clone()).collect();
    let card_short_map = crate::storage::resolve_unique_card_short_ids_sqlx(pool, &all_card_ids)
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
                card_id: card_short_map
                    .get(&card.node_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        asset_core::contracts::id_fragment::conversation_card_id_fragment(
                            &card.node_id,
                        )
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
                card_id: card_short_map
                    .get(&card.node_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        asset_core::contracts::id_fragment::conversation_card_id_fragment(
                            &card.node_id,
                        )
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
        turn_index: if known_total_turns.is_some() {
            turn.turn_index.max(0) as usize + 1
        } else {
            target_pos + 1
        },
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
    let sess_short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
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
        .unwrap_or_else(|| {
            asset_core::contracts::id_fragment::conversation_id_fragment(&detail.session.id)
        });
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
                || asset_core::contracts::id_fragment::conversation_id_fragment(&card.node_id)
                    == clean_card_id
                || asset_core::contracts::id_fragment::conversation_id_fragment(&card.part_id)
                    == clean_card_id;
            if matches {
                found_location = Some((turn_idx, card_idx, (*detail).clone(), cards.clone()));
                break 'outer;
            }
        }
    }

    let (_turn_pos, card_pos, turn_detail, cards) = found_location.ok_or_else(|| {
        AppError::NotFound(format!("card not found in session: {target_card_id}"))
    })?;
    let turn = &turn_detail.turn;
    let turn_short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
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
        .unwrap_or_else(|| asset_core::contracts::id_fragment::conversation_id_fragment(&turn.id));

    let start_idx = card_pos.saturating_sub(1);
    let end_idx = (card_pos + 2).min(cards.len());
    let neighborhood_ids: Vec<String> = cards[start_idx..end_idx]
        .iter()
        .map(|node| node.node_id.clone())
        .collect();
    let card_short_map =
        crate::storage::resolve_unique_card_short_ids_sqlx(pool, &neighborhood_ids)
            .await
            .unwrap_or_default();

    let target_node = &cards[card_pos];
    let target_meta = CardTargetMeta {
        card_id: card_short_map
            .get(&target_node.node_id)
            .cloned()
            .unwrap_or_else(|| {
                asset_core::contracts::id_fragment::conversation_card_id_fragment(
                    &target_node.node_id,
                )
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
                card_id: card_short_map
                    .get(&node.node_id)
                    .cloned()
                    .unwrap_or_else(|| {
                        asset_core::contracts::id_fragment::conversation_card_id_fragment(
                            &node.node_id,
                        )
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
        turn_index: turn.turn_index.max(0) as usize + 1,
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
pub(super) fn resolved_prompt_text(turn: &crate::model::ConversationTurn) -> String {
    if !turn.prompt.trim().is_empty() {
        turn.prompt.clone()
    } else if let Some(ref title) = turn.title {
        title.clone()
    } else {
        "Prompt".to_string()
    }
}
