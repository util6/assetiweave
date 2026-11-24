use crate::backend::application::{
    AppError, AppResult, AppService, ConversationCardGetParams, ConversationOutlineParams,
};
use crate::backend::domain::conversations::outline::{
    CardOutline, CardTargetMeta, ConversationOutlineDetailLevel, MatrixView, NeighborhoodCardRow,
    SessionOutline, SessionTurnFacts, SessionTurnRow, TurnCardRow, TurnOutline,
};
use crate::backend::domain::conversations::{
    assemble_turn_activities, available_layer_ids, extract_card_activity, find_layer,
    subagent_activity_summary, CardExtractorRegistry, CardInput, CardRole, ConversationCardDetail,
    ConversationOutline, ConversationQuestionDetail, ConversationRecordKind,
    ConversationSessionDetail, QaMode, SubagentDispatchAnchor, SubagentSessionLink,
};
use crate::backend::domain::{ConversationPartKind, ConversationPartRole};
use crate::backend::store::conversations::outline::ResolvedOutlineTarget;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

impl AppService {
    pub async fn get_conversation_outline(
        &self,
        params: ConversationOutlineParams,
    ) -> AppResult<ConversationOutline> {
        let pool = self.pool();
        let tenant_id = self.tenant_id();
        let target =
            crate::backend::store::resolve_outline_target_sqlx(pool, tenant_id, &params.id)
                .await
                .map_err(AppError::from)?;

        let (record_kind, session_id) = match &target {
            ResolvedOutlineTarget::Session {
                record_kind,
                session_id,
            }
            | ResolvedOutlineTarget::Turn {
                record_kind,
                session_id,
                ..
            }
            | ResolvedOutlineTarget::Card {
                record_kind,
                session_id,
                ..
            } => (*record_kind, session_id.as_str()),
        };
        let detail = load_session_detail_by_kind(pool, tenant_id, record_kind, session_id).await?;

        match target {
            ResolvedOutlineTarget::Session { .. } => {
                build_session_outline(detail, params.detail_level, params.layer.as_deref())
            }
            ResolvedOutlineTarget::Turn { turn_id, .. } => {
                build_turn_outline(detail, &turn_id, params.layer.as_deref())
            }
            ResolvedOutlineTarget::Card {
                turn_id, card_id, ..
            } => build_card_outline(detail, &turn_id, &card_id),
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
                .map(|s| s.qa_mode != QaMode::None)
                .unwrap_or(false)
        } else {
            matches!(
                detail_level,
                ConversationOutlineDetailLevel::Qa | ConversationOutlineDetailLevel::Full
            )
        };
        if is_qa_like {
            let total_bytes = serde_json::to_vec(&items).map(|v| v.len()).unwrap_or(0);
            if total_bytes > 64 * 1024 {
                for item in &mut items {
                    degrade_outline_to_qa_digest(item);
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

        let non_empty = |frag: String, raw: String| if frag.is_empty() { raw } else { frag };
        let short_card_id =
            crate::backend::domain::conversation_id_fragment(&block.locator.block_id);
        let short_session_id =
            crate::backend::domain::conversation_id_fragment(&block.locator.session_id);
        let short_turn_id =
            crate::backend::domain::conversation_id_fragment(&block.locator.turn_id);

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
    tenant_id: &str,
    record_kind: ConversationRecordKind,
    session_id: &str,
) -> AppResult<ConversationSessionDetail> {
    match record_kind {
        ConversationRecordKind::Session => {
            crate::backend::store::load_conversation_session_detail_sqlx(
                pool, tenant_id, session_id,
            )
            .await
            .map_err(AppError::external)
        }
        ConversationRecordKind::Web => {
            crate::backend::store::load_web_record_session_detail_sqlx(pool, tenant_id, session_id)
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
    question: &ConversationQuestionDetail,
    turn_id: &str,
) -> BTreeMap<String, SubagentDispatchAnchor> {
    question
        .parts
        .iter()
        .filter(|part| part.turn_id == turn_id && part.kind == ConversationPartKind::Subagent)
        .filter_map(|part| {
            SubagentDispatchAnchor::from_metadata(part.metadata_json.as_deref())
                .map(|anchor| (part.id.clone(), anchor))
        })
        .collect()
}

fn collect_turn_cards(question: &ConversationQuestionDetail, turn_id: &str) -> Vec<SimpleCardNode> {
    let anchors = subagent_anchors_by_part(question, turn_id);
    let mut turn_nodes: Vec<_> = question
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

    let mut unprojected_parts: Vec<_> = question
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

fn build_session_outline(
    detail: ConversationSessionDetail,
    detail_level: ConversationOutlineDetailLevel,
    layer: Option<&str>,
) -> AppResult<ConversationOutline> {
    let session_short_id = crate::backend::domain::conversation_id_fragment(&detail.session.id);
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

    let mut all_turns = Vec::new();
    let registry = CardExtractorRegistry::default();

    let need_cards_and_activities = if let Some(spec) = layer_spec {
        spec.carries_process()
    } else {
        matches!(
            detail_level,
            ConversationOutlineDetailLevel::Default | ConversationOutlineDetailLevel::Full
        )
    };

    for question in &detail.questions {
        for turn in &question.turns {
            let (activities, cards_count) = if need_cards_and_activities {
                let cards = collect_turn_cards(question, &turn.id);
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

            let question_text = if !turn.prompt.trim().is_empty() {
                turn.prompt.clone()
            } else if let Some(ref title) = question.question.title {
                title.clone()
            } else {
                "Question".to_string()
            };

            let answer = if let Some(spec) = layer_spec {
                match spec.qa_mode {
                    QaMode::None => None,
                    QaMode::Digest => turn.response.as_deref().map(truncate_qa_digest),
                    QaMode::Full => turn.response.clone(),
                }
            } else if detail_level == ConversationOutlineDetailLevel::QaDigest {
                turn.response.as_deref().map(truncate_qa_digest)
            } else {
                turn.response.clone()
            };

            all_turns.push((
                turn.turn_index,
                SessionTurnFacts {
                    turn_id: crate::backend::domain::conversation_id_fragment(&turn.id),
                    question: question_text,
                    activities,
                    cards: cards_count,
                    answer,
                    started_at: Some(turn.started_at.clone()),
                },
            ));
        }
    }

    all_turns.sort_by_key(|(turn_index, _)| *turn_index);
    let total_turns = all_turns.len();

    let (columns, rows) = if let Some(spec) = layer_spec {
        let cols = spec.columns();
        let r = all_turns
            .into_iter()
            .enumerate()
            .map(|(index, (_, facts))| SessionTurnRow::from_facts_and_layer(spec, index + 1, facts))
            .collect();
        (cols, r)
    } else {
        let cols = SessionTurnRow::columns(detail_level);
        let r = all_turns
            .into_iter()
            .enumerate()
            .map(|(index, (_, facts))| SessionTurnRow::from_facts(detail_level, index + 1, facts))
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

fn build_turn_outline(
    detail: ConversationSessionDetail,
    target_turn_id: &str,
    layer: Option<&str>,
) -> AppResult<ConversationOutline> {
    let session_short_id = crate::backend::domain::conversation_id_fragment(&detail.session.id);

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

    let mut turns_with_questions = Vec::new();
    for question in &detail.questions {
        for turn in &question.turns {
            turns_with_questions.push((turn.clone(), question));
        }
    }
    turns_with_questions.sort_by_key(|(turn, _)| turn.turn_index);
    let total_turns = turns_with_questions.len();

    let clean_target = target_turn_id.trim();
    let target_idx = turns_with_questions.iter().position(|(t, _)| {
        t.id == clean_target
            || crate::backend::domain::conversation_id_fragment(&t.id) == clean_target
    });

    let target_pos = target_idx.ok_or_else(|| {
        AppError::NotFound(format!("turn not found in session: {target_turn_id}"))
    })?;

    let (turn, question) = &turns_with_questions[target_pos];
    let turn_short_id = crate::backend::domain::conversation_id_fragment(&turn.id);
    let cards = collect_turn_cards(question, &turn.id);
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
                card_id: crate::backend::domain::conversation_id_fragment(&card.node_id),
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
                card_id: crate::backend::domain::conversation_id_fragment(&card.node_id),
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

    let user_question = if !turn.prompt.trim().is_empty() {
        turn.prompt.clone()
    } else if let Some(ref title) = question.question.title {
        title.clone()
    } else {
        "Question".to_string()
    };

    Ok(ConversationOutline::Turn(TurnOutline {
        session_id: session_short_id,
        turn_id: turn_short_id,
        turn_index: target_pos + 1,
        total_turns,
        user_question,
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

fn build_card_outline(
    detail: ConversationSessionDetail,
    _target_turn_id: &str,
    target_card_id: &str,
) -> AppResult<ConversationOutline> {
    let session_short_id = crate::backend::domain::conversation_id_fragment(&detail.session.id);
    let clean_card_id = target_card_id.trim();

    let mut turns_with_cards = Vec::new();
    for question in &detail.questions {
        for turn in &question.turns {
            let cards = collect_turn_cards(question, &turn.id);
            turns_with_cards.push((turn.clone(), question.clone(), cards));
        }
    }
    turns_with_cards.sort_by_key(|(t, _, _)| t.turn_index);

    let mut found_location = None;
    'outer: for (turn_idx, (turn, question, cards)) in turns_with_cards.iter().enumerate() {
        for (card_idx, card) in cards.iter().enumerate() {
            let matches = card.node_id == clean_card_id
                || card.part_id == clean_card_id
                || crate::backend::domain::conversation_id_fragment(&card.node_id) == clean_card_id
                || crate::backend::domain::conversation_id_fragment(&card.part_id) == clean_card_id;
            if matches {
                found_location = Some((
                    turn_idx,
                    card_idx,
                    turn.clone(),
                    question.clone(),
                    cards.clone(),
                ));
                break 'outer;
            }
        }
    }

    let (turn_pos, card_pos, turn, question, cards) = found_location.ok_or_else(|| {
        AppError::NotFound(format!("card not found in session: {target_card_id}"))
    })?;

    let target_node = &cards[card_pos];
    let target_meta = CardTargetMeta {
        card_id: crate::backend::domain::conversation_id_fragment(&target_node.node_id),
        order: card_pos + 1,
        kind: target_node.node_type.clone(),
        label: target_node.command_label.clone(),
        status: target_node.status.clone(),
        chars: target_node.content_chars,
    };

    let start_idx = card_pos.saturating_sub(1);
    let end_idx = (card_pos + 2).min(cards.len());

    let neighbor_rows: Vec<NeighborhoodCardRow> = cards[start_idx..end_idx]
        .iter()
        .enumerate()
        .map(|(offset, node)| {
            let actual_order = start_idx + offset + 1;
            let is_target = actual_order == card_pos + 1;
            NeighborhoodCardRow {
                order: actual_order,
                card_id: crate::backend::domain::conversation_id_fragment(&node.node_id),
                kind: node.node_type.clone(),
                label: node.command_label.clone(),
                is_target,
            }
        })
        .collect();

    let user_question = if !turn.prompt.trim().is_empty() {
        turn.prompt.clone()
    } else if let Some(ref title) = question.question.title {
        title.clone()
    } else {
        "Question".to_string()
    };

    Ok(ConversationOutline::Card(CardOutline {
        session_id: session_short_id,
        turn_id: crate::backend::domain::conversation_id_fragment(&turn.id),
        turn_index: turn_pos + 1,
        turn_user_question: user_question,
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

/// Truncates an answer for QA digest: if length > 500 characters,
/// keep head 200 chars + `... [省略 N 字] ...` + tail 300 chars.
pub fn truncate_qa_digest(text: &str) -> String {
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
pub fn degrade_outline_to_qa_digest(outline: &mut ConversationOutline) {
    if let ConversationOutline::Session(session_outline) = outline {
        for row in &mut session_outline.turns.rows {
            if let SessionTurnRow::Qa {
                answer: Some(ans), ..
            }
            | SessionTurnRow::Full {
                answer: Some(ans), ..
            } = row
            {
                *ans = truncate_qa_digest(ans);
            }
        }
    }
}

#[cfg(test)]
#[path = "outline_tests.rs"]
mod tests;
