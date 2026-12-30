use crate::model::ConversationRecordKind;
use crate::model::ConversationSessionListItem;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::AssertSqlSafe;
use sqlx::Row;
use sqlx::SqlitePool;

use super::short_id::{
    build_ambiguous_id_error_sqlx, validate_min_hex_prefix_len, RawAmbiguousCandidate,
};
use crate::model::id::{
    derive_part_id, derive_turn_id, encode_hex, format_canonical_session_id,
    parse_canonical_session_id_parts, parse_session_id_prefix, SessionIdBytes, SessionIdKeyLookup,
    SessionIdTail,
};
use crate::model::{parse_id_key_prefix, IdKeyLookup};
use crate::search::search_records::{
    load_search_session_ids_by_id_fragment_sqlx, load_search_sessions_sqlx,
};
use crate::storage::three_tier::ThreeTierTables;

/// Queries `*_sessions` by binary `BLOB(16)` `session_id` lookup (exact or range).
pub async fn query_sessions_by_binary_lookup(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    lookup: &SessionIdKeyLookup,
    limit: i64,
) -> StoreResult<Vec<(SessionIdBytes, SessionIdTail, String)>> {
    let tables = ThreeTierTables::for_kind(kind);
    let rows = match lookup {
        SessionIdKeyLookup::Exact(head, _) => {
            let sql = format!(
                "SELECT session_id, id_hash_tail FROM {} WHERE session_id = ?1 LIMIT 1",
                tables.sessions
            );
            sqlx::query(AssertSqlSafe(sql))
                .bind(head.as_slice())
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
        }
        SessionIdKeyLookup::Range {
            low,
            high: Some(high),
        } => {
            let sql = format!(
                "SELECT session_id, id_hash_tail FROM {} \
                 WHERE session_id >= ?1 AND session_id < ?2 LIMIT ?3",
                tables.sessions
            );
            sqlx::query(AssertSqlSafe(sql))
                .bind(low.as_slice())
                .bind(high.as_slice())
                .bind(limit)
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
        }
        SessionIdKeyLookup::Range { low, high: None } => {
            let sql = format!(
                "SELECT session_id, id_hash_tail FROM {} WHERE session_id >= ?1 LIMIT ?2",
                tables.sessions
            );
            sqlx::query(AssertSqlSafe(sql))
                .bind(low.as_slice())
                .bind(limit)
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
        }
    };
    let tail_filter = match lookup {
        SessionIdKeyLookup::Exact(_, tail_prefix) => tail_prefix.as_deref(),
        SessionIdKeyLookup::Range { .. } => None,
    };
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        if let Some(prefix) = tail_filter {
            if !encode_hex(&tail).starts_with(prefix) {
                continue;
            }
        }
        let canonical = format_canonical_session_id(kind, &head, &tail);
        out.push((head, tail, canonical));
    }
    Ok(out)
}

/// Queries `*_turns` via `idx_*_turns_id_key` (`BLOB(8)`) joined with `*_sessions`,
/// returning `(canonical_turn_id, canonical_session_id, id_key)`.
pub(crate) async fn query_turns_by_id_key(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    lookup: &IdKeyLookup,
    normalized_hex: &str,
    limit: i64,
) -> StoreResult<Vec<(String, String, [u8; 8])>> {
    let tables = ThreeTierTables::for_kind(kind);
    let (clause, low_vec, high_vec) = match lookup {
        IdKeyLookup::Exact(key) => ("t.id_key = ?1", key.to_vec(), None),
        IdKeyLookup::Range {
            low,
            high: Some(high),
        } => (
            "t.id_key >= ?1 AND t.id_key < ?2",
            low.to_vec(),
            Some(high.to_vec()),
        ),
        IdKeyLookup::Range { low, high: None } => ("t.id_key >= ?1", low.to_vec(), None),
    };
    let sql = format!(
        "SELECT t.session_id, s.id_hash_tail, t.turn_index, t.id_key \
         FROM {turns} t \
         JOIN {sessions} s ON s.session_id = t.session_id \
         WHERE {clause} LIMIT ?{limit_param}",
        turns = tables.turns,
        sessions = tables.sessions,
        limit_param = if high_vec.is_some() { 3 } else { 2 },
    );
    let mut q = sqlx::query(AssertSqlSafe(sql)).bind(low_vec);
    if let Some(high) = high_vec {
        q = q.bind(high);
    }
    q = q.bind(limit);
    let rows = q.fetch_all(pool).await.map_err(StoreError::external)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let key_vec: Vec<u8> = row.try_get("id_key").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail), Ok(id_key)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
            <[u8; 8]>::try_from(key_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let canonical_sid = format_canonical_session_id(kind, &head, &tail);
        let canonical_tid = derive_turn_id(tables.turn_id_prefix, &canonical_sid, turn_index);
        let digest = canonical_tid
            .strip_prefix(&format!("{}-", tables.turn_id_prefix))
            .unwrap_or(&canonical_tid);
        if digest.starts_with(normalized_hex)
            || (normalized_hex.len() <= 16 && encode_hex(&id_key).starts_with(normalized_hex))
        {
            out.push((canonical_tid, canonical_sid, id_key));
        }
    }
    Ok(out)
}

/// Queries `*_part_index` (`WITHOUT ROWID`, clustered by `id_key BLOB(8)`) joined with
/// `*_sessions`, returning `(canonical_session_id, canonical_turn_id, part_index, id_key)`.
/// Covers command items, retained parts, and answer cards uniformly.
pub(crate) async fn query_part_index_by_id_key(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    lookup: &IdKeyLookup,
    limit: i64,
) -> StoreResult<Vec<(String, String, i64, Vec<u8>)>> {
    let tables = ThreeTierTables::for_kind(kind);
    let (clause, low_vec, high_vec) = match lookup {
        IdKeyLookup::Exact(key) => ("pi.id_key = ?1", key.to_vec(), None),
        IdKeyLookup::Range {
            low,
            high: Some(high),
        } => (
            "pi.id_key >= ?1 AND pi.id_key < ?2",
            low.to_vec(),
            Some(high.to_vec()),
        ),
        IdKeyLookup::Range { low, high: None } => ("pi.id_key >= ?1", low.to_vec(), None),
    };
    let limit_param = if high_vec.is_some() { 3 } else { 2 };
    let sql = format!(
        "SELECT pi.session_id, s.id_hash_tail, pi.turn_index, pi.part_index, pi.id_key \
         FROM {pi} pi \
         JOIN {sessions} s ON s.session_id = pi.session_id \
         WHERE {clause} LIMIT ?{limit_param}",
        pi = tables.part_index,
        sessions = tables.sessions,
    );
    let mut q = sqlx::query(AssertSqlSafe(sql)).bind(low_vec);
    if let Some(high) = high_vec {
        q = q.bind(high);
    }
    q = q.bind(limit);
    let rows = q.fetch_all(pool).await.map_err(StoreError::external)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let part_index: i64 = row.try_get("part_index").map_err(StoreError::external)?;
        let id_key: Vec<u8> = row.try_get("id_key").map_err(StoreError::external)?;
        let canonical_sid = format_canonical_session_id(kind, &head, &tail);
        let canonical_tid = derive_turn_id(tables.turn_id_prefix, &canonical_sid, turn_index);
        out.push((canonical_sid, canonical_tid, part_index, id_key));
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub async fn list_conversation_sessions_by_id_fragment_sqlx(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: &str,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let fragment = crate::model::conversation_id_search_fragment(query).ok_or_else(|| {
        StoreError::Validation(
            "conversation short ID must be 8 to 32 hexadecimal characters".to_string(),
        )
    })?;
    let tables = record_kind.tables();
    let session_ids = load_search_session_ids_by_id_fragment_sqlx(pool, tables, &fragment).await?;
    if session_ids.is_empty() {
        return Ok(Vec::new());
    }
    let session_ids_json = serde_json::to_string(&session_ids).map_err(StoreError::external)?;
    let sessions =
        load_search_sessions_sqlx(pool, tables, adapter_id, source_id, Some(&session_ids_json))
            .await?;
    Ok(sessions.into_iter().skip(offset).take(limit).collect())
}

pub async fn resolve_conversation_session_id_prefix_sqlx(
    pool: &SqlitePool,
    prefix_or_id: &str,
) -> StoreResult<String> {
    if prefix_or_id.len() >= 85 && prefix_or_id.starts_with("conversation-session-") {
        return Ok(prefix_or_id.to_string());
    }
    validate_min_hex_prefix_len(prefix_or_id)?;
    let rows = match parse_session_id_prefix(prefix_or_id) {
        Some((lookup, _, _)) => {
            query_sessions_by_binary_lookup(pool, ConversationRecordKind::Session, &lookup, 11)
                .await?
                .into_iter()
                .map(|(_, _, canonical)| canonical)
                .collect()
        }
        None => Vec::new(),
    };

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no session matches prefix {:?}",
            prefix_or_id
        )));
    }
    if rows.len() > 1 {
        let raw_candidates: Vec<RawAmbiguousCandidate> = rows
            .iter()
            .map(|id| RawAmbiguousCandidate {
                kind: "session".to_string(),
                full_id: id.clone(),
                session_id: id.clone(),
                is_web: false,
            })
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, prefix_or_id, &raw_candidates).await);
    }
    Ok(rows[0].clone())
}

pub async fn resolve_conversation_turn_id_prefix_sqlx(
    pool: &SqlitePool,
    prefix_or_id: &str,
) -> StoreResult<String> {
    if prefix_or_id.len() >= 82 && prefix_or_id.starts_with("conversation-turn-") {
        return Ok(prefix_or_id.to_string());
    }
    validate_min_hex_prefix_len(prefix_or_id)?;
    let clean = prefix_or_id
        .trim()
        .strip_prefix("conversation-turn-")
        .or_else(|| prefix_or_id.trim().strip_prefix("conversation-question-"))
        .or_else(|| prefix_or_id.trim().strip_prefix("turn-"))
        .or_else(|| prefix_or_id.trim().strip_prefix("question-"))
        .unwrap_or_else(|| prefix_or_id.trim());
    let rows = match parse_id_key_prefix(clean) {
        Some(parsed) => {
            query_turns_by_id_key(
                pool,
                ConversationRecordKind::Session,
                &parsed.lookup,
                &parsed.normalized_hex,
                11,
            )
            .await?
        }
        None => Vec::new(),
    };

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no turn matches prefix {:?}",
            prefix_or_id
        )));
    }
    if rows.len() > 1 {
        let raw_candidates: Vec<RawAmbiguousCandidate> = rows
            .iter()
            .map(|(tid, sid, _)| RawAmbiguousCandidate {
                kind: "turn".to_string(),
                full_id: tid.clone(),
                session_id: sid.clone(),
                is_web: false,
            })
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, prefix_or_id, &raw_candidates).await);
    }
    Ok(rows[0].0.clone())
}

pub async fn resolve_conversation_part_id_prefix_sqlx(
    pool: &SqlitePool,
    prefix_or_id: &str,
) -> StoreResult<String> {
    let trimmed = prefix_or_id.trim();
    validate_min_hex_prefix_len(trimmed)?;

    use crate::model::IdPrefixEntityKind;
    let (clean_hash, explicit_entity_kind) =
        if let Some(stripped) = trimmed.strip_prefix("conversation-part-") {
            (stripped, Some(IdPrefixEntityKind::Part))
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-part-") {
            (stripped, Some(IdPrefixEntityKind::WebPart))
        } else if let Some(stripped) = trimmed.strip_prefix("part-") {
            (stripped, Some(IdPrefixEntityKind::Part))
        } else if trimmed.starts_with("conversation-session-")
            || trimmed.starts_with("web-record-session-")
            || trimmed.starts_with("session-")
            || trimmed.starts_with("conversation-turn-")
            || trimmed.starts_with("web-record-turn-")
            || trimmed.starts_with("turn-")
        {
            return Err(StoreError::NotFound(format!(
                "no part matches prefix {:?}",
                prefix_or_id
            )));
        } else {
            (trimmed, None)
        };

    let mut rows: Vec<(String, String, bool)> = Vec::new();
    if let Some(parsed) = parse_id_key_prefix(clean_hash) {
        let allow_conversation = explicit_entity_kind.is_none()
            || explicit_entity_kind == Some(IdPrefixEntityKind::Part);
        let allow_web = explicit_entity_kind.is_none()
            || explicit_entity_kind == Some(IdPrefixEntityKind::WebPart);

        for (allowed, kind, part_prefix) in [
            (
                allow_conversation,
                ConversationRecordKind::Session,
                "conversation-part",
            ),
            (allow_web, ConversationRecordKind::Web, "web-record-part"),
        ] {
            if !allowed {
                continue;
            }
            let part_rows = query_part_index_by_id_key(pool, kind, &parsed.lookup, 16).await?;
            for (session_id, turn_id, part_index, id_key) in part_rows {
                let full_id = derive_part_id(part_prefix, &turn_id, part_index);
                let hash_part = full_id
                    .strip_prefix(&format!("{part_prefix}-"))
                    .unwrap_or(&full_id);
                let id_key_hex = encode_hex(&id_key);
                if (hash_part.starts_with(&parsed.normalized_hex)
                    || (parsed.normalized_hex.len() <= 16
                        && id_key_hex.starts_with(&parsed.normalized_hex))
                    || full_id.starts_with(trimmed)
                    || full_id == trimmed)
                    && !rows.iter().any(|(existing, _, _)| existing == &full_id)
                {
                    rows.push((
                        full_id,
                        session_id,
                        matches!(kind, ConversationRecordKind::Web),
                    ));
                }
            }
        }
    }

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no part matches prefix {:?}",
            prefix_or_id
        )));
    }
    if rows.len() > 1 {
        let raw_candidates: Vec<RawAmbiguousCandidate> = rows
            .iter()
            .map(|(id, session_id, is_web)| RawAmbiguousCandidate {
                kind: "card".to_string(),
                full_id: id.clone(),
                session_id: session_id.clone(),
                is_web: *is_web,
            })
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, prefix_or_id, &raw_candidates).await);
    }
    Ok(rows[0].0.clone())
}

#[allow(dead_code)]
pub(crate) fn canonical_session_exists_check_bytes(
    canonical: &str,
) -> Option<(SessionIdBytes, SessionIdTail)> {
    parse_canonical_session_id_parts(canonical)
}

pub use super::prefixes_any::resolve_any_id_to_session_id_sqlx;
