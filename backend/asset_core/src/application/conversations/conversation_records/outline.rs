use crate::backend::application::conversations::service::ConversationsService;
#[path = "outline_targets.rs"]
mod targets;
use targets::{
    build_card_outline, build_session_outline_qa_only, build_turn_outline, resolved_prompt_text,
};
pub use targets::{
    degrade_outline_to_answer_summary, truncate_answer_adaptive, truncate_answer_summary,
};

use crate::backend::application::{
    AppError, AppResult, ConversationCardGetParams, ConversationOutlineParams,
};
use crate::backend::domain::conversations::outline::{
    ConversationOutlineDetailLevel, MatrixView, SessionOutline, SessionTurnFacts, SessionTurnRow,
};
use crate::backend::domain::conversations::{
    assemble_turn_activities, available_layer_ids, find_layer, is_answer_card_kind,
    is_answer_semantic_role, strip_prompt_system_shells, subagent_activity_summary, AnswerMode,
    CardExtractorRegistry, CardInput, ConversationCardDetail, ConversationOutline,
    ConversationRecordKind, ConversationSessionDetail, ConversationTurnDetail,
    SubagentDispatchAnchor, SubagentSessionLink, SESSION_SHORT_ID_BASE_LEN, TURN_SHORT_ID_BASE_LEN,
};
use crate::backend::domain::{ConversationPartKind, ConversationPartRole};
use crate::backend::store::conversations::outline::ResolvedOutlineTarget;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

/// Session-level QA byte budget for `--layer outline` (#491).
/// Sessions whose stripped prompts + answers fit within this budget return full
/// untruncated answers in a single hop; larger sessions trim adaptively and
/// attach `answer_card_id` + `detail_chars` so callers can selectively drill down.
pub const OUTLINE_QA_SESSION_BUDGET_BYTES: usize = 48 * 1024;
pub(super) const ADAPTIVE_ANSWER_MAX_CHARS: usize = 2_500;
pub(super) const ADAPTIVE_ANSWER_MIN_CHARS: usize = 400;

impl ConversationsService {
    pub async fn get_conversation_outline(
        &self,
        params: ConversationOutlineParams,
    ) -> AppResult<ConversationOutline> {
        let pool = self.kernel.read_pool();
        let target = crate::backend::store::resolve_outline_target_sqlx(pool, &params.id)
            .await
            .map_err(AppError::from)?;

        match target {
            ResolvedOutlineTarget::Session {
                record_kind,
                session_id,
            } => {
                let layer_spec = if let Some(layer_id) = params.layer.as_deref() {
                    Some(find_layer(layer_id).ok_or_else(|| {
                        AppError::Validation(format!(
                            "Unknown layer '{layer_id}'. Available layers: {}",
                            available_layer_ids().join(", ")
                        ))
                    })?)
                } else {
                    None
                };
                let need_cards_and_activities = if let Some(spec) = layer_spec {
                    spec.carries_process()
                } else {
                    matches!(
                        params.detail_level,
                        ConversationOutlineDetailLevel::Default
                            | ConversationOutlineDetailLevel::Full
                    )
                };
                if !need_cards_and_activities {
                    return build_session_outline_qa_only(
                        pool,
                        record_kind,
                        &session_id,
                        params.detail_level,
                        layer_spec,
                    )
                    .await;
                }
                let detail = load_session_detail_by_kind(pool, record_kind, &session_id).await?;
                build_session_outline(
                    pool,
                    record_kind,
                    detail,
                    params.detail_level,
                    params.layer.as_deref(),
                )
                .await
            }
            ResolvedOutlineTarget::Turn {
                record_kind,
                session_id,
                turn_id,
            } => {
                let (sid_bytes, _, session) =
                    crate::backend::store::conversations::three_tier::resolve_session_row_by_canonical_id(
                        pool,
                        record_kind,
                        &session_id,
                    )
                    .await
                    .map_err(AppError::from)?
                    .ok_or_else(|| AppError::NotFound(format!("session not found: {session_id}")))?;
                let tables =
                    crate::backend::store::conversations::three_tier::ThreeTierTables::for_kind(
                        record_kind,
                    );
                let total_turns: usize = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(format!(
                    "SELECT COUNT(*) FROM {} WHERE session_id = ?1",
                    tables.turns
                )))
                .bind(sid_bytes.as_slice())
                .fetch_one(pool)
                .await
                .map_err(AppError::external)?
                .max(0) as usize;
                let (_, _, turn_index) =
                    crate::backend::store::conversations::three_tier::resolve_turn_id_by_key_sqlx(
                        pool,
                        record_kind,
                        &turn_id,
                    )
                    .await
                    .map_err(AppError::from)?
                    .ok_or_else(|| {
                        AppError::NotFound(format!("turn not found in session: {turn_id}"))
                    })?;
                let turn_detail =
                    crate::backend::store::conversations::three_tier::load_single_turn_detail_sqlx(
                        pool,
                        record_kind,
                        &sid_bytes,
                        &session.id,
                        turn_index,
                    )
                    .await
                    .map_err(AppError::from)?;
                let detail = ConversationSessionDetail {
                    session,
                    short_id: String::new(),
                    turns: vec![turn_detail],
                    resolved_model_tags: BTreeMap::new(),
                };
                build_turn_outline(
                    pool,
                    record_kind,
                    detail,
                    &turn_id,
                    params.layer.as_deref(),
                    Some(total_turns),
                )
                .await
            }
            ResolvedOutlineTarget::Card {
                record_kind,
                session_id,
                turn_id,
                card_id,
            } => {
                let (sid_bytes, _, session) =
                    crate::backend::store::conversations::three_tier::resolve_session_row_by_canonical_id(
                        pool,
                        record_kind,
                        &session_id,
                    )
                    .await
                    .map_err(AppError::from)?
                    .ok_or_else(|| AppError::NotFound(format!("session not found: {session_id}")))?;
                let (_, _, turn_index) =
                    crate::backend::store::conversations::three_tier::resolve_turn_id_by_key_sqlx(
                        pool,
                        record_kind,
                        &turn_id,
                    )
                    .await
                    .map_err(AppError::from)?
                    .ok_or_else(|| {
                        AppError::NotFound(format!("turn not found in session: {turn_id}"))
                    })?;
                let turn_detail =
                    crate::backend::store::conversations::three_tier::load_single_turn_detail_sqlx(
                        pool,
                        record_kind,
                        &sid_bytes,
                        &session.id,
                        turn_index,
                    )
                    .await
                    .map_err(AppError::from)?;
                let detail = ConversationSessionDetail {
                    session,
                    short_id: String::new(),
                    turns: vec![turn_detail],
                    resolved_model_tags: BTreeMap::new(),
                };
                build_card_outline(pool, record_kind, detail, &turn_id, &card_id).await
            }
        }
    }

    pub async fn get_conversation_outlines(
        &self,
        ids: &[String],
        detail_level: ConversationOutlineDetailLevel,
    ) -> AppResult<ConversationOutline> {
        self.get_conversation_outlines_with_layer(ids, detail_level, None)
            .await
    }

    pub async fn get_conversation_outlines_with_layer(
        &self,
        ids: &[String],
        detail_level: ConversationOutlineDetailLevel,
        layer: Option<String>,
    ) -> AppResult<ConversationOutline> {
        if ids.is_empty() {
            return Ok(ConversationOutline::Batch {
                items: Vec::new(),
                truncated: false,
            });
        }
        if ids.len() == 1 {
            return self
                .get_conversation_outline(ConversationOutlineParams {
                    id: ids[0].clone(),
                    detail_level,
                    layer,
                })
                .await;
        }

        let mut items = Vec::with_capacity(ids.len());
        for id in ids {
            let item = self
                .get_conversation_outline(ConversationOutlineParams {
                    id: id.clone(),
                    detail_level,
                    layer: layer.clone(),
                })
                .await?;
            items.push(item);
        }

        let mut truncated = false;
        let is_qa_like = if let Some(ref l) = layer {
            find_layer(l)
                .map(|s| s.answer_mode != AnswerMode::None)
                .unwrap_or(false)
        } else {
            matches!(detail_level, ConversationOutlineDetailLevel::Full)
        };
        if is_qa_like {
            let total_bytes = serde_json::to_vec(&items).map(|v| v.len()).unwrap_or(0);
            if total_bytes > 64 * 1024 {
                for item in &mut items {
                    degrade_outline_to_answer_summary(item);
                }
                truncated = true;
            }
        }

        Ok(ConversationOutline::Batch { items, truncated })
    }

    pub async fn get_conversation_card(
        &self,
        params: ConversationCardGetParams,
    ) -> AppResult<ConversationCardDetail> {
        let block = self
            .get_conversation_block(crate::backend::application::ConversationBlockGetParams {
                block_id: params.card_id.clone(),
            })
            .await?;

        let pool = self.kernel.read_pool();
        let (sess_table, sess_prefix, turn_table, turn_prefix) =
            if block.locator.record_kind == "web" {
                (
                    "web_record_sessions",
                    "web-record-session-",
                    "web_record_turns",
                    "web-record-turn-",
                )
            } else {
                (
                    "conversation_sessions",
                    "conversation-session-",
                    "conversation_turns",
                    "conversation-turn-",
                )
            };
        let short_card_id =
            crate::backend::store::resolve_unique_card_short_id_sqlx(pool, &block.locator.block_id)
                .await
                .unwrap_or_else(|_| {
                    crate::backend::domain::conversation_card_id_fragment(&block.locator.block_id)
                });
        let sess_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
            pool,
            sess_table,
            sess_prefix,
            std::slice::from_ref(&block.locator.session_id),
            SESSION_SHORT_ID_BASE_LEN,
        )
        .await
        .unwrap_or_default();
        let turn_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
            pool,
            turn_table,
            turn_prefix,
            std::slice::from_ref(&block.locator.turn_id),
            TURN_SHORT_ID_BASE_LEN,
        )
        .await
        .unwrap_or_default();

        let non_empty = |frag: String, raw: String| if frag.is_empty() { raw } else { frag };
        let short_session_id = sess_map
            .get(&block.locator.session_id)
            .cloned()
            .unwrap_or_else(|| {
                crate::backend::domain::conversation_id_fragment(&block.locator.session_id)
            });
        let short_turn_id = turn_map
            .get(&block.locator.turn_id)
            .cloned()
            .unwrap_or_else(|| {
                crate::backend::domain::conversation_id_fragment(&block.locator.turn_id)
            });

        Ok(ConversationCardDetail {
            card_id: non_empty(short_card_id, block.locator.block_id),
            session_id: non_empty(short_session_id, block.locator.session_id),
            turn_id: non_empty(short_turn_id, block.locator.turn_id),
            kind: block.locator.kind,
            label: block.locator.label,
            status: block.locator.status,
            content: block.content,
        })
    }
}

async fn load_session_detail_by_kind(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    session_id: &str,
) -> AppResult<ConversationSessionDetail> {
    match record_kind {
        ConversationRecordKind::Session => {
            crate::backend::store::load_conversation_session_detail_sqlx(pool, session_id)
                .await
                .map_err(AppError::external)
        }
        ConversationRecordKind::Web => {
            crate::backend::store::load_web_record_session_detail_sqlx(pool, session_id)
                .await
                .map_err(AppError::external)
        }
    }
}

#[derive(Clone)]
struct SimpleCardNode {
    node_id: String,
    part_id: String,
    node_type: String,
    command_label: Option<String>,
    status: Option<String>,
    content_chars: usize,
    semantic_role: Option<String>,
    file_path: Option<String>,
    content: Option<String>,
    /// 命中 `kind == "subagent"` 的委派锚点时携带父子下钻信息。
    anchor: Option<SubagentDispatchAnchor>,
}

impl SimpleCardNode {
    fn as_card_input(&self) -> CardInput<'_> {
        CardInput {
            card_kind: &self.node_type,
            semantic_role: self.semantic_role.as_deref(),
            command_label: self.command_label.as_deref(),
            status: self.status.as_deref(),
            file_path: self.file_path.as_deref(),
            content: self.content.as_deref().unwrap_or(""),
            title: None,
            anchor: self.anchor.as_ref(),
        }
    }
}

/// 一轮内所有委派锚点的结构化属性，按 Part 主键索引。
fn subagent_anchors_by_part(
    detail: &ConversationTurnDetail,
    turn_id: &str,
) -> BTreeMap<String, SubagentDispatchAnchor> {
    detail
        .parts
        .iter()
        .filter(|part| part.turn_id == turn_id && part.kind == ConversationPartKind::Subagent)
        .filter_map(|part| {
            SubagentDispatchAnchor::from_metadata(part.metadata_json.as_deref())
                .map(|anchor| (part.id.clone(), anchor))
        })
        .collect()
}

fn collect_turn_cards(detail: &ConversationTurnDetail, turn_id: &str) -> Vec<SimpleCardNode> {
    let anchors = subagent_anchors_by_part(detail, turn_id);
    let mut turn_nodes: Vec<_> = detail
        .projected_content_nodes
        .iter()
        .filter(|node| node.turn_id == turn_id)
        .collect();
    turn_nodes.sort_by_key(|node| (node.part_order, node.node_order));

    let mut cards: Vec<SimpleCardNode> = turn_nodes
        .into_iter()
        .map(|node| SimpleCardNode {
            node_id: node.node_id.clone(),
            part_id: node.part_id.clone(),
            node_type: node.node_type.clone(),
            command_label: node.command_label.clone(),
            status: node.status.clone(),
            content_chars: node.content.chars().count(),
            semantic_role: node.semantic_role.clone(),
            file_path: node.file_path.clone(),
            content: Some(node.content.clone()),
            anchor: anchors.get(&node.part_id).cloned(),
        })
        .collect();

    let mut unprojected_parts: Vec<_> = detail
        .parts
        .iter()
        .filter(|p| p.turn_id == turn_id && p.role != ConversationPartRole::User)
        .filter(|p| !cards.iter().any(|c| c.part_id == p.id))
        .collect();
    unprojected_parts.sort_by_key(|p| p.part_index);

    for part in unprojected_parts {
        let text_ref = part.text.as_deref().or(part.command.as_deref());
        let semantic_role = part
            .content_card
            .as_ref()
            .and_then(|c| c.semantic_role.clone());
        cards.push(SimpleCardNode {
            node_id: part.id.clone(),
            part_id: part.id.clone(),
            node_type: part.kind.as_str().to_string(),
            command_label: part.command_label.clone(),
            status: part.status.clone(),
            content_chars: text_ref.map_or(0, |t| t.chars().count()),
            semantic_role,
            file_path: part.file_path.clone(),
            content: text_ref.map(|s| s.to_string()),
            anchor: anchors.get(&part.id).cloned(),
        });
    }

    cards
}

/// 一轮的 activities 摘要：命令标签在前，子代理委派段固定压在末尾。
///
/// 委派段不参与 15 条截断——它是下钻到子会话的唯一入口，不能被高密度命令刷掉。
fn turn_activities(cards: &[SimpleCardNode]) -> Vec<String> {
    let mut acts = Vec::new();
    for card in cards.iter().filter(|card| card.anchor.is_none()) {
        if let Some(ref label) = card.command_label {
            let trimmed = label.trim();
            if !trimmed.is_empty() && acts.last().map(|s: &String| s.as_str()) != Some(trimmed) {
                acts.push(trimmed.to_string());
            }
        }
    }
    if acts.len() > 15 {
        acts.truncate(15);
    }
    let anchors: Vec<SubagentDispatchAnchor> = cards
        .iter()
        .filter_map(|card| card.anchor.clone())
        .collect();
    if let Some(summary) = subagent_activity_summary(&anchors) {
        acts.push(summary);
    }
    acts
}

fn table_names_for_kind(
    record_kind: ConversationRecordKind,
) -> (&'static str, &'static str, &'static str, &'static str) {
    match record_kind {
        ConversationRecordKind::Session => (
            "conversation_sessions",
            "conversation-session-",
            "conversation_turns",
            "conversation-turn-",
        ),
        ConversationRecordKind::Web => (
            "web_record_sessions",
            "web-record-session-",
            "web_record_turns",
            "web-record-turn-",
        ),
    }
}

fn is_answer_node(node: &SimpleCardNode) -> bool {
    is_answer_card_kind(&node.node_type)
        || node
            .semantic_role
            .as_deref()
            .is_some_and(is_answer_semantic_role)
}

fn derive_answer_card_and_detail_chars(
    record_kind: ConversationRecordKind,
    turn_detail: &ConversationTurnDetail,
) -> (Option<String>, usize) {
    let cards = collect_turn_cards(turn_detail, &turn_detail.turn.id);
    let mut answer_card_id = cards
        .iter()
        .rev()
        .find(|c| is_answer_node(c))
        .map(|c| c.part_id.clone());
    if answer_card_id.is_none()
        && turn_detail
            .turn
            .response
            .as_deref()
            .is_some_and(|r| !r.trim().is_empty())
    {
        let tables = crate::backend::store::conversations::three_tier::ThreeTierTables::for_kind(
            record_kind,
        );
        let process: Option<crate::backend::domain::conversations::triad::TurnProcess> =
            turn_detail
                .turn
                .process
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok());
        let stored_parts: Vec<crate::backend::domain::conversations::turn_doc::StoredTurnPart> =
            Vec::new();
        let metrics = crate::backend::domain::conversations::turn_doc::compute_turn_metrics(
            &turn_detail.turn.prompt,
            turn_detail.turn.response.as_deref(),
            process.as_ref(),
            &stored_parts,
        );
        if let Some(ans_seq) = metrics.answer_part_idx {
            answer_card_id = Some(crate::backend::domain::conversations::id::derive_part_id(
                tables.part_id_prefix,
                &turn_detail.turn.id,
                ans_seq,
            ));
        }
    }
    let detail_chars: usize = cards
        .iter()
        .filter(|c| !is_answer_node(c) && Some(c.part_id.as_str()) != answer_card_id.as_deref())
        .map(|c| c.content_chars)
        .sum();
    (answer_card_id, detail_chars)
}

async fn build_session_outline(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    detail: ConversationSessionDetail,
    detail_level: ConversationOutlineDetailLevel,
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
    let turn_ids: Vec<String> = detail.turns.iter().map(|t| t.turn.id.clone()).collect();
    let turn_short_map = crate::backend::store::resolve_unique_short_ids_for_table_sqlx(
        pool,
        turn_table,
        turn_prefix,
        &turn_ids,
        TURN_SHORT_ID_BASE_LEN,
    )
    .await
    .unwrap_or_default();
    let link = SubagentSessionLink::from_session(
        &detail.session.execution_origin,
        detail.session.execution_purpose.as_deref(),
    );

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

    let registry = CardExtractorRegistry::default();
    let need_cards_and_activities = if let Some(spec) = layer_spec {
        spec.carries_process()
    } else {
        matches!(
            detail_level,
            ConversationOutlineDetailLevel::Default | ConversationOutlineDetailLevel::Full
        )
    };
    let is_digest_layer = layer_spec.is_some_and(|spec| spec.answer_mode == AnswerMode::Digest);

    struct PendingTurn {
        turn_index: i64,
        turn_id: String,
        prompt: String,
        activities: Vec<String>,
        cards_count: usize,
        raw_answer: Option<String>,
        answer_card_full_id: Option<String>,
        detail_chars: usize,
        started_at: Option<String>,
    }

    let mut pending = Vec::with_capacity(detail.turns.len());
    for turn_detail in &detail.turns {
        let turn = &turn_detail.turn;
        let (activities, cards_count) = if need_cards_and_activities {
            let cards = collect_turn_cards(turn_detail, &turn.id);
            let acts = if let Some(spec) = layer_spec {
                assemble_turn_activities(
                    cards.iter().map(SimpleCardNode::as_card_input),
                    spec,
                    &registry,
                )
            } else {
                turn_activities(&cards)
            };
            (acts, cards.len())
        } else {
            (Vec::new(), 0)
        };

        let prompt_text = strip_prompt_system_shells(&resolved_prompt_text(turn));
        let (answer_card_full_id, detail_chars) = if is_digest_layer {
            derive_answer_card_and_detail_chars(record_kind, turn_detail)
        } else {
            (None, 0)
        };
        let short_turn_id = turn_short_map
            .get(&turn.id)
            .cloned()
            .unwrap_or_else(|| crate::backend::domain::conversation_id_fragment(&turn.id));

        pending.push(PendingTurn {
            turn_index: turn.turn_index,
            turn_id: short_turn_id,
            prompt: prompt_text,
            activities,
            cards_count,
            raw_answer: turn.response.clone(),
            answer_card_full_id,
            detail_chars,
            started_at: Some(turn.started_at.clone()),
        });
    }

    pending.sort_by_key(|t| t.turn_index);

    // 48 KiB adaptive QA budget for `--layer outline` (#491).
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

    // Only resolve collision-aware 12-char answer_card_ids when trimming actually triggers.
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
        crate::backend::store::resolve_unique_card_short_ids_sqlx(pool, &needed_ids)
            .await
            .unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };

    let mut all_turns = Vec::with_capacity(pending.len());
    for item in pending {
        let answer = if let Some(spec) = layer_spec {
            match spec.answer_mode {
                AnswerMode::None => None,
                AnswerMode::Digest => match adaptive_answer_budget_chars {
                    None => item.raw_answer,
                    Some(budget_chars) => item.raw_answer.map(|ans| {
                        let short_card = item.answer_card_full_id.as_deref().map(|full| {
                            card_short_map.get(full).cloned().unwrap_or_else(|| {
                                crate::backend::domain::conversation_card_id_fragment(full)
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

        all_turns.push(SessionTurnFacts {
            turn_id: item.turn_id,
            prompt: item.prompt,
            activities: item.activities,
            cards: item.cards_count,
            answer,
            started_at: item.started_at,
        });
    }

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
        source_id: detail.session.source_id.clone(),
        total_turns,
        created_at: detail.session.started_at.clone(),
        parent_session_id: link
            .as_ref()
            .map(SubagentSessionLink::short_parent_session_id),
        agent_role: link.as_ref().and_then(|link| link.agent_role.clone()),
        turns: MatrixView { columns, rows },
    }))
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod tests;
