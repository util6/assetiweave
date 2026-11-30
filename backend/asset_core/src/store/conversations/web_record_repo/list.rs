use super::*;

pub async fn list_web_record_sessions_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    list_web_record_sessions_with_body_matches_sqlx(
        pool, tenant_id, adapter_id, source_id, query, None, None, limit, offset,
    )
    .await
}

/// Web 记录列表：正文命中由检索层给出会话集合（Tantivy 或事实回退）。
#[allow(clippy::too_many_arguments)]
pub async fn list_web_record_sessions_with_body_matches_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: Option<&str>,
    body_match_session_ids: Option<&[String]>,
    matching_raw_models_norm: Option<&[String]>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let needle = normalize_query(query);
    let id_needle = query.and_then(crate::backend::domain::conversation_id_search_term);
    let body_matches = body_match_session_ids
        .map(|session_ids| serde_json::to_string(session_ids).unwrap_or_else(|_| "[]".to_string()));
    let matching_models_json = matching_raw_models_norm
        .map(|models| serde_json::to_string(models).unwrap_or_else(|_| "[]".to_string()));
    let rows = sqlx::query_as::<_, WebRecordSessionListItemRow>(
        r#"
        SELECT s.id, s.source_id, s.adapter_id, s.external_id, s.title, NULL AS project_path,
               s.started_at, s.updated_at, s.source_locator, s.source_fingerprint,
               s.missing, s.created_at, s.imported_at,
               (
                   SELECT COUNT(*)
                   FROM web_record_turns t
                   WHERE t.tenant_id = s.tenant_id AND t.session_id = s.id
               ) AS turn_count
        FROM web_record_sessions s
        WHERE s.tenant_id = ?1
          AND (?2 IS NULL OR s.adapter_id = ?2)
          AND (?3 IS NULL OR s.source_id = ?3)
          AND (
              ?4 IS NULL
              OR instr(lower(s.title), ?4) > 0
              OR instr(lower(s.external_id), ?4) > 0
              OR (?5 IS NOT NULL AND instr(lower(s.id), ?5) > 0)
              OR (?8 IS NOT NULL AND s.id IN (SELECT value FROM json_each(?8)))
          )
          -- 模型标签筛选：与列表卡片展示聚合共用「非系统轮优先、全系统轮回退」口径。
          AND (
              ?9 IS NULL
              OR EXISTS (
                  SELECT 1
                  FROM web_record_turns mt
                  WHERE mt.tenant_id = s.tenant_id
                    AND mt.session_id = s.id
                    AND mt.model IS NOT NULL
                    AND TRIM(mt.model) != ''
                    AND LOWER(TRIM(mt.model)) IN (SELECT value FROM json_each(?9))
                    AND (
                        COALESCE(json_extract(mt.process, '$.prompt_kind'), '') <> 'system'
                        OR NOT EXISTS (
                            SELECT 1
                            FROM web_record_turns ns
                            WHERE ns.tenant_id = s.tenant_id
                              AND ns.session_id = s.id
                              AND COALESCE(json_extract(ns.process, '$.prompt_kind'), '') <> 'system'
                        )
                    )
              )
          )
        ORDER BY COALESCE(s.updated_at, s.imported_at) DESC, s.title ASC
        LIMIT ?6 OFFSET ?7
        "#,
    )
    .bind(tenant_id)
    .bind(adapter_id)
    .bind(source_id)
    .bind(needle.as_deref())
    .bind(id_needle.as_deref())
    .bind(
        i64::try_from(limit)
            .map_err(|_| format!("invalid web record limit: {limit}"))
            .map_err(StoreError::external)?,
    )
    .bind(
        i64::try_from(offset)
            .map_err(|_| format!("invalid web record offset: {offset}"))
            .map_err(StoreError::external)?,
    )
    .bind(body_matches.as_deref())
    .bind(matching_models_json.as_deref())
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    rows.into_iter()
        .map(|row| {
            let turn_count = usize::try_from(row.turn_count)
                .map_err(|_| "invalid web record turn count".to_string())
                .map_err(StoreError::external)?;
            Ok(ConversationSessionListItem {
                session: ConversationSession {
                    id: row.id,
                    source_id: row.source_id,
                    adapter_id: row.adapter_id,
                    external_id: row.external_id,
                    title: row.title,
                    project_path: row.project_path,
                    started_at: row.started_at,
                    updated_at: row.updated_at,
                    source_locator: row.source_locator,
                    source_fingerprint: row.source_fingerprint,
                    missing: row.missing == 1,
                    created_at: row.created_at,
                    imported_at: row.imported_at,
                    execution_origin: "user".to_string(),
                    execution_purpose: None,
                    user_visible: true,
                    last_cwd: None,
                },
                turn_count,
                latest_prompt: None,
                window_turn_count: None,
                window_start_turn_index: None,
                window_start_prompt: None,
                window_end_turn_index: None,
                window_end_prompt: None,
                model_tags: Vec::new(),
            })
        })
        .collect()
}

/// Resolve a possibly-short web-record session ID prefix to the full UUID.
/// Same semantics as `resolve_conversation_session_id_prefix_sqlx` but queries
/// the `web_record_sessions` table.
pub async fn resolve_web_record_session_id_prefix_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    input: &str,
) -> StoreResult<String> {
    if input.len() >= 83 && input.starts_with("web-record-session-") {
        return Ok(input.to_string());
    }
    let clean_prefix = input.strip_prefix("web-record-session-").unwrap_or(input);
    let like_pattern_verbatim = format!("{}%", input);
    let like_pattern_domain = format!("web-record-session-{}%", clean_prefix);

    let rows: Vec<String> = sqlx::query_scalar(
        r#"
        SELECT id FROM web_record_sessions
        WHERE tenant_id = ?1 AND (id LIKE ?2 OR id LIKE ?3)
        LIMIT 11
        "#,
    )
    .bind(tenant_id)
    .bind(&like_pattern_verbatim)
    .bind(&like_pattern_domain)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    match rows.len() {
        0 => Err(StoreError::NotFound(format!(
            "no web record session matches prefix \"{input}\""
        ))),
        1 => Ok(rows.into_iter().next().unwrap()),
        n => {
            let preview: Vec<&str> = rows.iter().take(5).map(|s| s.as_str()).collect();
            Err(StoreError::Conflict(format!(
                "ambiguous web record session prefix \"{input}\": {n} sessions match (e.g. {}). Use more characters to narrow down.",
                preview.join(", ")
            )))
        }
    }
}

pub async fn resolve_web_record_part_id_prefix_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    input: &str,
) -> StoreResult<String> {
    if input.len() >= 80 && input.starts_with("web-record-part-") {
        return Ok(input.to_string());
    }
    let clean_prefix = input.strip_prefix("web-record-part-").unwrap_or(input);

    let mut rows: Vec<String> = Vec::new();
    if let Some(parsed) = crate::backend::domain::parse_id_key_prefix(clean_prefix) {
        let part_rows: Vec<(String, i64)> = match parsed.lookup {
            crate::backend::domain::IdKeyLookup::Exact(key) => {
                sqlx::query_as(
                    "SELECT turn_id, part_index FROM web_record_parts WHERE tenant_id = ?1 AND id_key = ?2 LIMIT 11",
                )
                .bind(tenant_id)
                .bind(key.to_vec())
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
            }
            crate::backend::domain::IdKeyLookup::Range {
                low,
                high: Some(high),
            } => {
                sqlx::query_as(
                    "SELECT turn_id, part_index FROM web_record_parts WHERE tenant_id = ?1 AND id_key >= ?2 AND id_key < ?3 LIMIT 11",
                )
                .bind(tenant_id)
                .bind(low.to_vec())
                .bind(high.to_vec())
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
            }
            crate::backend::domain::IdKeyLookup::Range { low, high: None } => {
                sqlx::query_as(
                    "SELECT turn_id, part_index FROM web_record_parts WHERE tenant_id = ?1 AND id_key >= ?2 LIMIT 11",
                )
                .bind(tenant_id)
                .bind(low.to_vec())
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
            }
        };

        for (turn_id, part_index) in part_rows {
            let full_id = crate::backend::domain::derive_standard_part_id(
                "web-record-part",
                &turn_id,
                part_index,
            );
            let hash_part = full_id.strip_prefix("web-record-part-").unwrap_or(&full_id);
            if (hash_part.starts_with(&parsed.normalized_hex)
                || full_id.starts_with(input)
                || full_id == input)
                && !rows.contains(&full_id)
            {
                rows.push(full_id);
            }
        }

        let triad_candidates =
            crate::backend::store::conversations::conversation_repo::triad_locator::query_triad_parts_by_prefix(
                pool,
                tenant_id,
                &parsed.normalized_hex,
                false,
                true,
            )
            .await?;
        for cand in triad_candidates {
            if !rows.contains(&cand.full_id) {
                rows.push(cand.full_id);
            }
        }
    }

    match rows.len() {
        0 => Err(StoreError::NotFound(format!(
            "no web record part matches prefix \"{input}\""
        ))),
        1 => Ok(rows.into_iter().next().unwrap()),
        n => {
            let preview: Vec<&str> = rows.iter().take(5).map(|s| s.as_str()).collect();
            Err(StoreError::Conflict(format!(
                "ambiguous web record part prefix \"{input}\": {n} parts match (e.g. {}). Use more characters to narrow down.",
                preview.join(", ")
            )))
        }
    }
}

pub async fn load_web_record_session_detail_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_id: &str,
) -> StoreResult<ConversationSessionDetail> {
    let session_row = sqlx::query(
        r#"
        SELECT id, source_id, adapter_id, external_id, title, NULL AS project_path,
               started_at, updated_at, source_locator, source_fingerprint,
               missing, created_at, imported_at
        FROM web_record_sessions
        WHERE tenant_id = ?1 AND id = ?2
        "#,
    )
    .bind(tenant_id)
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?
    .ok_or_else(|| StoreError::NotFound(format!("web record session not found: {session_id}")))?;
    let session = map_sqlx_conversation_session(&session_row).map_err(StoreError::external)?;

    let turn_rows = sqlx::query_as::<_, ConversationTurnRow>(
        r#"
        SELECT t.id, t.session_id, t.turn_index, t.prompt, t.process, t.response,
               t.started_at, t.ended_at, t.model, t.imported_at
        FROM web_record_turns t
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

    let part_rows = sqlx::query_as::<_, (String, i64, String, Option<String>, Option<String>)>(
        r#"
        SELECT p.turn_id, p.part_index, p.kind, p.content, p.translated_text
        FROM web_record_parts p
        JOIN web_record_turns t ON t.tenant_id = p.tenant_id AND t.id = p.turn_id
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
    for (turn_id, part_index, kind, content, translated_text) in part_rows {
        triad_parts_by_turn.entry(turn_id).or_default().push(
            crate::backend::domain::conversations::triad::TriadPart {
                part_index,
                kind,
                content,
                attrs_json: None,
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
            &session.adapter_id,
            "web-record-part",
            &turn.id,
            &turn.prompt,
            process.as_ref(),
            turn.response.as_deref(),
            turn_parts,
        );
        parts_by_turn.insert(turn.id.clone(), restored);
    }

    let card_kinds_json = sqlx::query_scalar::<_, String>(
        "SELECT card_kinds_json FROM conversation_adapters WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(tenant_id)
    .bind(&session.adapter_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?
    .unwrap_or_else(|| "[]".to_string());
    let card_kinds: Vec<crate::backend::domain::ConversationCardKindDefinition> =
        decode_json_app(card_kinds_json)?;
    let groups = crate::backend::domain::conversations::fold_legacy_pseudo_turns(turns);
    let turn_details =
        build_turn_details_from_groups(groups, parts_by_turn, &session.adapter_id, &card_kinds)?;
    Ok(ConversationSessionDetail {
        session,
        turns: turn_details,
        resolved_model_tags: BTreeMap::new(),
    })
}

pub async fn update_web_record_part_translation_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<()> {
    let id_key = crate::backend::domain::derive_part_id_key(part_id)
        .ok_or_else(|| StoreError::NotFound(format!("invalid web record part id: {part_id}")))?;
    let result = sqlx::query(
        r#"
        UPDATE web_record_parts
        SET translated_text = ?1
        WHERE tenant_id = ?2 AND id_key = ?3
        "#,
    )
    .bind(translated_text)
    .bind(tenant_id)
    .bind(id_key.to_vec())
    .execute(pool)
    .await
    .map_err(StoreError::external)?;

    if result.rows_affected() == 0 {
        let updated = crate::backend::store::conversations::conversation_repo::triad_locator::update_triad_part_translation(
            pool,
            tenant_id,
            crate::backend::domain::ConversationRecordKind::Web,
            part_id,
            translated_text,
        )
        .await?;
        if !updated {
            return Err(StoreError::NotFound(format!(
                "web record part not found: {part_id}"
            )));
        }
    }

    Ok(())
}
