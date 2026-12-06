use super::search_records::*;
use super::search_snippets::*;
use super::*;

#[allow(clippy::too_many_arguments)]
pub async fn search_conversation_cards_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    record_kind: ConversationRecordKind,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    project_path: Option<&str>,
    query: &str,
    content_types: &[ConversationSearchCardType],
    semantic_roles: &[String],
    include_prompts: bool,
    include_cards: bool,
    include_answers: bool,
    since: Option<&str>,
    until: Option<&str>,
    timeline: bool,
    limit: usize,
    offset: usize,
    allowed_session_ids: Option<&BTreeSet<String>>,
) -> StoreResult<ConversationSearchPage> {
    let needle = normalize_query(Some(query))
        .ok_or_else(|| StoreError::external("conversation search query is required".to_string()))?;
    let id_fragment = crate::backend::domain::conversation_id_search_term(query)
        .map(|value| crate::backend::domain::conversation_id_fragment(&value));
    let project_path = fold_optional_path(project_path);
    let since = parse_search_time_bound(since, SearchTimeBound::Since)?;
    let until = parse_search_time_bound(until, SearchTimeBound::Until)?;
    let allowed_types = content_types.iter().cloned().collect::<BTreeSet<_>>();
    let normalized_allowed_semantic_roles = semantic_roles
        .iter()
        .map(|role| crate::backend::domain::normalize_conversation_semantic_key(role))
        .filter(|role| !role.is_empty())
        .collect::<BTreeSet<_>>();
    let all_types = BTreeSet::new();
    let adapter_card_kinds = load_search_adapter_card_kinds_sqlx(pool, tenant_id).await?;
    let tables = record_kind.tables();
    let id_matched_session_ids = if let Some(fragment) = id_fragment.as_deref() {
        let session_ids =
            load_search_session_ids_by_id_fragment_sqlx(pool, tenant_id, tables, fragment).await?;
        if session_ids.is_empty() {
            return Ok(ConversationSearchPage {
                total_count: 0,
                hits: Vec::new(),
            });
        }
        Some(session_ids)
    } else {
        None
    };
    let selected_session_ids = match (id_matched_session_ids, allowed_session_ids) {
        (Some(id_matched), Some(allowed)) => id_matched
            .intersection(allowed)
            .cloned()
            .collect::<BTreeSet<_>>(),
        (Some(id_matched), None) => id_matched,
        (None, Some(allowed)) => allowed.clone(),
        (None, None) => BTreeSet::new(),
    };
    if (id_fragment.is_some() || allowed_session_ids.is_some()) && selected_session_ids.is_empty() {
        return Ok(ConversationSearchPage {
            total_count: 0,
            hits: Vec::new(),
        });
    }
    let session_ids_json = if id_fragment.is_some() || allowed_session_ids.is_some() {
        Some(serde_json::to_string(&selected_session_ids).map_err(StoreError::external)?)
    } else {
        None
    };
    let mut sessions = load_search_sessions_sqlx(
        pool,
        tenant_id,
        tables,
        adapter_id,
        source_id,
        session_ids_json.as_deref(),
    )
    .await?;
    if timeline {
        sessions.sort_by(|left, right| {
            conversation_session_search_time(&left.session)
                .cmp(&conversation_session_search_time(&right.session))
                .then_with(|| left.session.title.cmp(&right.session.title))
        });
    }
    let mut turns_by_session = load_search_turns_sqlx(
        pool,
        tenant_id,
        tables,
        adapter_id,
        source_id,
        session_ids_json.as_deref(),
    )
    .await?;
    let mut parts_by_turn = load_search_parts_sqlx(
        pool,
        tenant_id,
        tables,
        adapter_id,
        source_id,
        session_ids_json.as_deref(),
    )
    .await?;
    let mut hits = Vec::new();

    for session_item in sessions {
        let session = &session_item.session;
        if let Some(project_path) = project_path.as_deref() {
            let session_project = fold_optional_path(session.project_path.as_deref());
            if session_project.as_deref() != Some(project_path) {
                continue;
            }
        }
        if since.is_some() || until.is_some() {
            let Some(session_time) = conversation_session_search_time(session) else {
                continue;
            };
            if let Some(since) = since.as_ref() {
                if &session_time < since {
                    continue;
                }
            }
            if let Some(until) = until.as_ref() {
                if &session_time > until {
                    continue;
                }
            }
        }

        let mut session_turns = turns_by_session.remove(&session.id).unwrap_or_default();
        session_turns.sort_by(|left, right| {
            left.turn_index
                .cmp(&right.turn_index)
                .then_with(|| left.id.cmp(&right.id))
        });
        for turn in session_turns {
            let turn_id = turn.id.clone();
            let turn_index = usize::try_from(turn.turn_index).unwrap_or(0);
            let prompt_title = search_prompt_title(&turn.prompt);
            let prompt_block_id = format!("{turn_id}-prompt");
            if include_prompts {
                push_search_hit_if_matching(
                    &mut hits,
                    &needle,
                    &all_types,
                    &session_item,
                    turn_id.clone(),
                    turn_index,
                    &prompt_title,
                    None,
                    prompt_block_id.clone(),
                    ConversationSearchCardType::prompt(),
                    &turn.prompt,
                    id_fragment.as_deref(),
                    &[&session.id, &turn_id, &prompt_block_id],
                    turn.prompt_kind.as_deref(),
                );
            }

            if !include_cards && !include_answers {
                continue;
            }
            let restored_parts = parts_by_turn.remove(&turn_id).unwrap_or_default();

            for part in restored_parts {
                for entry in search_entries_for_part(
                    &part,
                    &session.adapter_id,
                    adapter_card_kinds
                        .get(&session.adapter_id)
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                ) {
                    let entry_is_answer = is_answer_entry(&entry);
                    if !include_answers && entry_is_answer {
                        continue;
                    }
                    if !include_cards {
                        if !entry_is_answer {
                            continue;
                        }
                    } else if !allowed_types.is_empty()
                        || !normalized_allowed_semantic_roles.is_empty()
                    {
                        let matches_card_kind = !allowed_types.is_empty()
                            && (allowed_types.contains(&entry.card_type)
                                || allowed_types.iter().any(|allowed| {
                                    entry
                                        .card_type
                                        .as_str()
                                        .ends_with(&format!(".{}", allowed.as_str()))
                                        || (crate::backend::domain::is_answer_card_kind(
                                            allowed.as_str(),
                                        ) && entry_is_answer)
                                }));
                        let matches_semantic_role = !normalized_allowed_semantic_roles.is_empty()
                            && entry
                                .semantic_role
                                .as_deref()
                                .map(crate::backend::domain::normalize_conversation_semantic_key)
                                .is_some_and(|role| {
                                    normalized_allowed_semantic_roles.contains(&role)
                                });
                        if !(matches_card_kind || matches_semantic_role) {
                            continue;
                        }
                    }
                    let entry_block_id = entry.block_id.clone();
                    push_search_hit_if_matching(
                        &mut hits,
                        &needle,
                        &all_types,
                        &session_item,
                        turn_id.clone(),
                        turn_index,
                        &prompt_title,
                        Some(part.id.clone()),
                        entry.block_id,
                        entry.card_type,
                        &entry.text,
                        id_fragment.as_deref(),
                        &[&session.id, &turn_id, &part.id, &entry_block_id],
                        None,
                    );
                }
            }
        }
    }

    let total_count = hits.len();
    Ok(ConversationSearchPage {
        total_count,
        hits: hits.into_iter().skip(offset).take(limit).collect(),
    })
}

pub async fn hydrate_conversation_search_matches_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    record_kind: ConversationRecordKind,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: &str,
    matches: crate::backend::domain::ConversationSearchMatches,
) -> StoreResult<ConversationSearchPage> {
    let tables = record_kind.tables();
    let adapter_card_kinds = load_search_adapter_card_kinds_sqlx(pool, tenant_id).await?;
    let session_ids = matches
        .hits
        .iter()
        .map(|matched| matched.session_id.as_str())
        .collect::<BTreeSet<_>>();
    let session_ids_json = serde_json::to_string(&session_ids).map_err(StoreError::external)?;
    let sessions = load_search_sessions_sqlx(
        pool,
        tenant_id,
        tables,
        adapter_id,
        source_id,
        Some(&session_ids_json),
    )
    .await?
    .into_iter()
    .map(|item| (item.session.id.clone(), item))
    .collect::<BTreeMap<_, _>>();
    let turns_by_session = load_search_turns_sqlx(
        pool,
        tenant_id,
        tables,
        adapter_id,
        source_id,
        Some(&session_ids_json),
    )
    .await?;
    let turns = turns_by_session
        .into_values()
        .flatten()
        .map(|item| (item.id.clone(), item))
        .collect::<BTreeMap<_, _>>();
    let parts_by_turn = load_search_parts_sqlx(
        pool,
        tenant_id,
        tables,
        adapter_id,
        source_id,
        Some(&session_ids_json),
    )
    .await?;
    let parts = parts_by_turn
        .values()
        .flatten()
        .cloned()
        .map(|item| (item.id.clone(), item))
        .collect::<BTreeMap<_, _>>();
    let needle = normalize_query(Some(query))
        .ok_or_else(|| StoreError::external("conversation search query is required".to_string()))?;
    let id_fragment = crate::backend::domain::conversation_id_search_term(query)
        .map(|value| crate::backend::domain::conversation_id_fragment(&value));
    let mut hits = Vec::with_capacity(matches.hits.len());

    for matched in matches.hits {
        let turn_id = matched.turn_id.clone();
        let matched_by_id = id_fragment.as_deref().is_some_and(|fragment| {
            [
                matched.session_id.as_str(),
                turn_id.as_str(),
                matched.part_id.as_str(),
                matched.document_id.as_str(),
            ]
            .into_iter()
            .any(|value| crate::backend::domain::conversation_id_fragment(value) == fragment)
        });
        let session = sessions.get(&matched.session_id).ok_or_else(|| {
            StoreError::external("conversation search index hydration missed a session".to_string())
        })?;
        let turn = turns.get(&turn_id).ok_or_else(|| {
            StoreError::external("conversation search index hydration missed a turn".to_string())
        })?;
        let prompt_title = search_prompt_title(&turn.prompt);
        let turn_index = usize::try_from(turn.turn_index).unwrap_or(0);
        // 新代索引产出 `prompt` 文档；历史代索引仍可能标记为 `question`。
        let is_prompt_card = matched.card_type == "prompt" || matched.card_type == "question";
        let (part_id, text) = if is_prompt_card {
            (None, turn.prompt.clone())
        } else if let Some(signal) = corpus_signal_from_document_id(&matched.document_id) {
            // 高信号语料文档：正文由策略从已提交事实重新生成，不再回读展示卡片，
            // 因此索引与展示契约解耦，也不会把过程噪音当成命中片段。
            let empty = Vec::new();
            let turn_parts = parts_by_turn.get(&turn_id).unwrap_or(&empty);
            let documents =
                crate::backend::domain::conversations::search_corpus::current_search_corpus_policy(
                )
                .extract(
                    &crate::backend::domain::conversations::search_corpus::CorpusTurnFacts {
                        turn_id: &turn.id,
                        prompt: &turn.prompt,
                        response: turn.response.as_deref(),
                        parts: turn_parts,
                    },
                );
            let document = documents
                .into_iter()
                .find(|document| document.signal == signal)
                .ok_or_else(|| {
                    StoreError::external(
                        "conversation search index hydration missed a corpus document".to_string(),
                    )
                })?;
            // 最终回答仍指向承载它的零件，命中可以原样深链到具体内容节点。
            let answer_part_id = (signal
                == crate::backend::domain::conversations::search_corpus::SearchCorpusSignal::Answer)
                .then(|| {
                    turn_parts
                        .iter()
                        .find(|part| {
                            part.text
                                .as_deref()
                                .map(str::trim)
                                .is_some_and(|text| text == document.text.trim())
                        })
                        .map(|part| part.id.clone())
                })
                .flatten();
            (answer_part_id, document.text)
        } else {
            let part = parts.get(&matched.part_id).ok_or_else(|| {
                StoreError::external(
                    "conversation search index hydration missed a part".to_string(),
                )
            })?;
            let cards =
                crate::backend::domain::conversations::projection::project_conversation_content_cards(
                    part,
                    &session.session.adapter_id,
                    adapter_card_kinds
                        .get(&session.session.adapter_id)
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                )?;
            let card = cards
                .iter()
                .find(|card| card.node_id == matched.document_id)
                .ok_or_else(|| {
                    StoreError::external(
                        "conversation search index hydration missed a projected card".to_string(),
                    )
                })?;
            if card.kind != matched.card_type || card.part_id != part.id {
                return Err(StoreError::Validation(
                    "conversation search index hydration found stale card metadata".to_string(),
                ));
            }
            (Some(part.id.clone()), card.body.clone())
        };
        let card_type = if is_prompt_card {
            ConversationSearchCardType::prompt()
        } else {
            content_card_type_value(&matched.card_type).ok_or_else(|| {
                StoreError::external(
                    "conversation search index returned an invalid card type".to_string(),
                )
            })?
        };
        let link = crate::backend::domain::conversations::subagent_session_link(&session.session);
        hits.push(ConversationSearchHit {
            session: session.clone(),
            turn_id,
            turn_index,
            prompt_title,
            part_id,
            block_id: matched.document_id,
            card_type,
            snippet: if matched_by_id {
                leading_search_snippet(&text)
            } else {
                search_snippet(&text, &needle)
            },
            score: matched.score,
            parent_session_id: link.as_ref().map(|link| link.parent_session_id.clone()),
            parent_turn_index: link.as_ref().and_then(|link| link.parent_turn_index),
            incremental: None,
            highlight_segments: if matched_by_id {
                None
            } else {
                search_highlight_segments(&text, &needle)
            },
            prompt_kind: is_prompt_card.then(|| turn.prompt_kind.clone()).flatten(),
        });
    }
    Ok(ConversationSearchPage {
        total_count: matches.total_count,
        hits,
    })
}

/// 单条检索条目是否属于固定骨架里的轮次最终回答。
///
/// 判定只看显式语义角色与卡片名（`answer` / `<adapter>.answer`），不看正文，
/// 因此 `include_answers=false` 在事实回退扫描上与索引检索保持同一口径。
fn is_answer_entry(entry: &ConversationSearchEntry) -> bool {
    entry
        .semantic_role
        .as_deref()
        .is_some_and(crate::backend::domain::is_answer_semantic_role)
        || crate::backend::domain::is_answer_card_kind(entry.card_type.as_str())
}

/// 从索引文档标识里还原高信号语料信号。
///
/// 语料文档的标识形如 `<turn_id>:<signal>`；解析失败说明是历史卡片代际的文档，
/// 继续走原先的卡片投影水合路径。
fn corpus_signal_from_document_id(
    document_id: &str,
) -> Option<crate::backend::domain::conversations::search_corpus::SearchCorpusSignal> {
    use crate::backend::domain::conversations::search_corpus::SearchCorpusSignal;

    let (_, suffix) = document_id.rsplit_once(':')?;
    SearchCorpusSignal::ALL
        .into_iter()
        .find(|signal| signal.as_str() == suffix)
}
