use super::*;

pub async fn update_conversation_part_translation_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<()> {
    let id_key = crate::backend::domain::derive_part_id_key(part_id)
        .ok_or_else(|| StoreError::NotFound(format!("invalid conversation part id: {part_id}")))?;
    let mut tx = pool.begin().await.map_err(StoreError::external)?;
    let result = sqlx::query(
        r#"
        UPDATE conversation_parts
        SET translated_text = ?1
        WHERE tenant_id = ?2 AND id_key = ?3
        "#,
    )
    .bind(translated_text)
    .bind(tenant_id)
    .bind(id_key.as_slice())
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;

    if result.rows_affected() == 0 {
        let updated = triad_locator::update_triad_part_translation_tx(
            &mut tx,
            tenant_id,
            ConversationRecordKind::Session,
            part_id,
            translated_text,
        )
        .await?;
        if !updated {
            return Err(StoreError::NotFound(format!(
                "conversation part not found: {part_id}"
            )));
        }
    }

    super::bump_conversation_search_source_revision_sqlx_tx(&mut tx, tenant_id).await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

/// 由内存中的动态分组即时派生轮次详情：主轮次在前，历史伪轮次的 parts 折叠进同一详情。
pub(crate) fn build_turn_details_from_groups(
    groups: Vec<crate::backend::domain::conversations::FoldedTurnGroup<ConversationTurn>>,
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
        });
    }
    Ok(details)
}

pub(super) async fn load_conversation_turn_details_for_session_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_id: &str,
) -> StoreResult<Vec<ConversationTurnDetail>> {
    let (adapter_id, card_kinds) =
        load_conversation_card_projection_context_sqlx(pool, tenant_id, session_id).await?;

    let turn_rows = sqlx::query_as::<_, ConversationTurnRow>(
        r#"
        SELECT t.id, t.session_id, t.turn_index, t.prompt, t.process, t.response,
               t.started_at, t.ended_at, t.model, t.imported_at
        FROM conversation_turns t INDEXED BY idx_conversation_turns_tenant_session
        WHERE t.tenant_id = ?1 AND t.session_id = ?2
        ORDER BY t.turn_index ASC, t.id ASC
        "#,
    )
    .bind(tenant_id)
    .bind(session_id)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    let turns = turn_rows
        .into_iter()
        .map(ConversationTurnRow::into_turn)
        .collect::<Vec<_>>();

    let part_rows = sqlx::query_as::<
        _,
        (
            String,
            i64,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
        ),
    >(
        r#"
        SELECT p.turn_id, p.part_index, p.kind, p.content, p.attrs_json, p.translated_text
        FROM conversation_turns t INDEXED BY idx_conversation_turns_tenant_session
        JOIN conversation_parts p
          ON p.tenant_id = t.tenant_id AND p.turn_id = t.id
        WHERE t.tenant_id = ?1 AND t.session_id = ?2
        ORDER BY t.turn_index ASC, p.part_index ASC
        "#,
    )
    .bind(tenant_id)
    .bind(session_id)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    let mut triad_parts_by_turn: BTreeMap<
        String,
        Vec<crate::backend::domain::conversations::triad::TriadPart>,
    > = BTreeMap::new();
    for (turn_id, part_index, kind, content, attrs_json, translated_text) in part_rows {
        triad_parts_by_turn.entry(turn_id).or_default().push(
            crate::backend::domain::conversations::triad::TriadPart {
                part_index,
                kind,
                content,
                attrs_json,
                translated_text,
            },
        );
    }

    let mut parts_by_turn = BTreeMap::<String, Vec<ConversationPart>>::new();
    for turn in &turns {
        let empty_vec = Vec::new();
        let turn_parts = triad_parts_by_turn.get(&turn.id).unwrap_or(&empty_vec);
        let process: Option<crate::backend::domain::conversations::triad::TurnProcess> = turn
            .process
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok());
        let restored = crate::backend::domain::conversations::triad::merge_turn_triad(
            &adapter_id,
            "conversation-part",
            &turn.id,
            &turn.prompt,
            process.as_ref(),
            turn.response.as_deref(),
            turn_parts,
        );
        parts_by_turn.insert(turn.id.clone(), restored);
    }

    let groups = crate::backend::domain::conversations::fold_legacy_pseudo_turns(turns);
    build_turn_details_from_groups(groups, parts_by_turn, &adapter_id, &card_kinds)
}

pub(super) async fn load_conversation_card_projection_context_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_id: &str,
) -> StoreResult<(String, Vec<ConversationCardKindDefinition>)> {
    load_conversation_card_projection_context_for_record_sqlx(
        pool,
        tenant_id,
        ConversationRecordKind::Session,
        session_id,
    )
    .await
}

pub(super) async fn load_conversation_card_projection_context_for_record_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    record_kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<(String, Vec<ConversationCardKindDefinition>)> {
    let tables = record_kind.tables();
    let adapter_id = sqlx::query_scalar::<_, String>(AssertSqlSafe(format!(
        "SELECT adapter_id FROM {} WHERE tenant_id = ?1 AND id = ?2",
        tables.sessions
    )))
    .bind(tenant_id)
    .bind(session_id)
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)?;
    let card_kinds_json = sqlx::query_scalar::<_, String>(
        "SELECT card_kinds_json FROM conversation_adapters WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(tenant_id)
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
        role: crate::backend::domain::ConversationPartRole::User,
        content_length: turn.prompt.chars().count(),
        language: None,
        cwd: None,
        status: None,
        exit_code: None,
    }
}

pub(super) fn conversation_card_block_locator(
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
    Ok(project_conversation_content_nodes(
        turn_orders,
        parts,
        |part| {
            crate::backend::domain::conversations::projection::project_conversation_content_cards(
                part, adapter_id, card_kinds,
            )
            .map(|cards| {
                cards
                    .into_iter()
                    .map(ConversationContentNodeCandidate::from)
                    .collect()
            })
        },
    )?)
}
