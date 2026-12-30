use super::*;
use crate::model::id::{
    derive_part_id, parse_canonical_session_id_parts, parse_session_id_prefix, SessionIdBytes,
};
use crate::model::ConversationRecordKind;
use crate::model::ConversationSession;
use crate::model::ConversationSessionDetail;
use crate::model::ConversationSessionListItem;
use crate::storage::conversation_repo::prefixes::{
    query_part_index_by_id_key, query_sessions_by_binary_lookup,
};
use crate::storage::three_tier::{
    load_session_turns_hydrated_sqlx, resolve_session_row_by_canonical_id,
};
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::Sqlite;
use sqlx::SqlitePool;
use std::collections::BTreeMap;

#[allow(dead_code)]
pub async fn list_web_record_sessions_sqlx(
    pool: &SqlitePool,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    list_web_record_sessions_with_body_matches_sqlx(
        pool, adapter_id, source_id, query, None, None, limit, offset,
    )
    .await
}

/// Web 记录列表：正文命中由检索层给出会话集合（Tantivy 或事实回退）。
#[allow(clippy::too_many_arguments)]
pub async fn list_web_record_sessions_with_body_matches_sqlx(
    pool: &SqlitePool,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: Option<&str>,
    body_match_session_ids: Option<&[String]>,
    matching_raw_models_norm: Option<&[String]>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let needle = normalize_query(query);
    let id_needle = query.and_then(crate::model::conversation_id_search_term);
    let body_match_bytes: Option<Vec<SessionIdBytes>> = body_match_session_ids.map(|ids| {
        ids.iter()
            .filter_map(|raw| parse_canonical_session_id_parts(raw).map(|(h, _)| h))
            .collect()
    });
    let matching_models_json = matching_raw_models_norm
        .map(|models| serde_json::to_string(models).unwrap_or_else(|_| "[]".to_string()));
    let limit = i64::try_from(limit)
        .map_err(|_| format!("invalid web record limit: {limit}"))
        .map_err(StoreError::external)?;
    let offset = i64::try_from(offset)
        .map_err(|_| format!("invalid web record offset: {offset}"))
        .map_err(StoreError::external)?;

    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
        "SELECT s.session_id, s.id_hash_tail, s.source_id, s.adapter_id, s.external_id, \
                s.title, NULL AS project_path, s.started_at, s.updated_at, s.source_locator, \
                s.source_fingerprint, s.missing, s.created_at, s.imported_at, s.turn_count, \
                s.latest_prompt_preview AS latest_prompt \
         FROM web_record_sessions s WHERE 1 = 1 ",
    );
    if let Some(adapter_id) = adapter_id {
        qb.push("AND s.adapter_id = ")
            .push_bind(adapter_id)
            .push(" ");
    }
    if let Some(source_id) = source_id {
        qb.push("AND s.source_id = ").push_bind(source_id).push(" ");
    }
    if let Some(ref q) = needle {
        qb.push("AND (instr(lower(s.title), ")
            .push_bind(q.as_str())
            .push(") > 0 OR instr(lower(s.external_id), ")
            .push_bind(q.as_str())
            .push(") > 0");
        if let Some(ref id_q) = id_needle {
            qb.push(" OR instr(lower('web-record-session-' || hex(s.session_id) || hex(s.id_hash_tail)), ")
                .push_bind(id_q.as_str())
                .push(") > 0");
        }
        if let Some(ref ids) = body_match_bytes {
            if !ids.is_empty() {
                qb.push(" OR s.session_id IN (");
                let mut sep = qb.separated(", ");
                for sid in ids {
                    sep.push_bind(sid.as_slice());
                }
                sep.push_unseparated(")");
            }
        }
        qb.push(") ");
    }
    if let Some(ref models_json) = matching_models_json {
        qb.push(
            "AND EXISTS (SELECT 1 FROM web_record_turns mt \
             WHERE mt.session_id = s.session_id \
               AND mt.model IS NOT NULL AND TRIM(mt.model) != '' \
               AND LOWER(TRIM(mt.model)) IN (SELECT value FROM json_each(",
        )
        .push_bind(models_json.as_str())
        .push(
            ")) AND (COALESCE(mt.prompt_kind, '') <> 'system' \
                 OR NOT EXISTS (SELECT 1 FROM web_record_turns ns \
                     WHERE ns.session_id = s.session_id \
                       AND ns.model IS NOT NULL AND TRIM(ns.model) != '' \
                       AND COALESCE(ns.prompt_kind, '') <> 'system'))) ",
        );
    }
    qb.push("ORDER BY COALESCE(s.updated_at, s.imported_at) DESC, s.title ASC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<WebRecordSessionListItemRow> = qb
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;

    rows.into_iter()
        .map(|row| {
            let id = row.canonical_id()?;
            let turn_count = usize::try_from(row.turn_count)
                .map_err(|_| "invalid web record turn count".to_string())
                .map_err(StoreError::external)?;
            Ok(ConversationSessionListItem {
                session: ConversationSession {
                    id,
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
                short_id: String::new(),
                turn_count,
                latest_prompt: row
                    .latest_prompt
                    .filter(|s| !s.is_empty())
                    .map(|s| s.chars().take(160).collect()),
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

/// Resolve a possibly-short web-record session ID prefix via binary PK lookup.
pub async fn resolve_web_record_session_id_prefix_sqlx(
    pool: &SqlitePool,
    input: &str,
) -> StoreResult<String> {
    if input.len() >= 83 && input.starts_with("web-record-session-") {
        return Ok(input.to_string());
    }
    let rows: Vec<String> = match parse_session_id_prefix(input) {
        Some((lookup, _, _)) => {
            query_sessions_by_binary_lookup(pool, ConversationRecordKind::Web, &lookup, 11)
                .await?
                .into_iter()
                .map(|(_, _, canonical)| canonical)
                .collect()
        }
        None => Vec::new(),
    };

    match rows.len() {
        0 => Err(StoreError::NotFound(format!(
            "no web record session matches prefix \"{input}\""
        ))),
        1 => Ok(rows.into_iter().next().unwrap()),
        _ => {
            let raw: Vec<crate::storage::conversation_repo::short_id::RawAmbiguousCandidate> = rows
                .into_iter()
                .map(
                    |id| crate::storage::conversation_repo::short_id::RawAmbiguousCandidate {
                        kind: "session".to_string(),
                        full_id: id.clone(),
                        session_id: id,
                        is_web: true,
                    },
                )
                .collect();
            Err(
                crate::storage::conversation_repo::short_id::build_ambiguous_id_error_sqlx(
                    pool, input, &raw,
                )
                .await,
            )
        }
    }
}

pub async fn resolve_web_record_part_id_prefix_sqlx(
    pool: &SqlitePool,
    input: &str,
) -> StoreResult<String> {
    if input.len() >= 80 && input.starts_with("web-record-part-") {
        return Ok(input.to_string());
    }
    let clean_prefix = input.strip_prefix("web-record-part-").unwrap_or(input);

    let mut rows: Vec<(String, String)> = Vec::new();
    if let Some(parsed) = crate::model::parse_id_key_prefix(clean_prefix) {
        let part_rows =
            query_part_index_by_id_key(pool, ConversationRecordKind::Web, &parsed.lookup, 16)
                .await?;
        for (session_id, turn_id, part_index, _) in part_rows {
            let full_id = derive_part_id("web-record-part", &turn_id, part_index);
            let hash_part = full_id.strip_prefix("web-record-part-").unwrap_or(&full_id);
            if (hash_part.starts_with(&parsed.normalized_hex)
                || full_id.starts_with(input)
                || full_id == input)
                && !rows.iter().any(|(existing, _)| existing == &full_id)
            {
                rows.push((full_id, session_id));
            }
        }
    }

    match rows.len() {
        0 => Err(StoreError::NotFound(format!(
            "no web record part matches prefix \"{input}\""
        ))),
        1 => Ok(rows.into_iter().next().unwrap().0),
        _ => {
            let raw: Vec<crate::storage::conversation_repo::short_id::RawAmbiguousCandidate> = rows
                .into_iter()
                .map(|(id, session_id)| {
                    crate::storage::conversation_repo::short_id::RawAmbiguousCandidate {
                        kind: "card".to_string(),
                        full_id: id,
                        session_id,
                        is_web: true,
                    }
                })
                .collect();
            Err(
                crate::storage::conversation_repo::short_id::build_ambiguous_id_error_sqlx(
                    pool, input, &raw,
                )
                .await,
            )
        }
    }
}

pub async fn load_web_record_session_detail_sqlx(
    pool: &SqlitePool,
    session_id: &str,
) -> StoreResult<ConversationSessionDetail> {
    let (sid_bytes, _tail, session) =
        resolve_session_row_by_canonical_id(pool, ConversationRecordKind::Web, session_id)
            .await?
            .ok_or_else(|| {
                StoreError::NotFound(format!("web record session not found: {session_id}"))
            })?;
    let turn_details = load_session_turns_hydrated_sqlx(
        pool,
        ConversationRecordKind::Web,
        &sid_bytes,
        &session.id,
    )
    .await?;
    Ok(ConversationSessionDetail {
        session,
        short_id: String::new(),
        turns: turn_details,
        resolved_model_tags: BTreeMap::new(),
    })
}

pub async fn update_web_record_part_translation_sqlx(
    pool: &SqlitePool,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<()> {
    crate::translation::translations::update_part_translation_sqlx(
        pool,
        ConversationRecordKind::Web,
        part_id,
        translated_text,
    )
    .await
}

/// 按来源聚合已导入的网页会话数量：`web_sync.source_id` -> 会话数。
pub async fn count_web_record_sessions_by_source_sqlx(
    pool: &SqlitePool,
) -> StoreResult<std::collections::HashMap<String, u64>> {
    let rows = sqlx::query_as::<_, (String, i64)>(
        "SELECT source_id, COUNT(*) FROM web_record_sessions GROUP BY source_id",
    )
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    Ok(rows
        .into_iter()
        .map(|(source_id, count)| (source_id, count.max(0) as u64))
        .collect())
}
