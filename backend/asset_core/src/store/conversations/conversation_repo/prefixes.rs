use super::search_records::{
    load_search_session_ids_by_id_fragment_sqlx, load_search_sessions_sqlx,
};
use super::short_id::{
    build_ambiguous_id_error_sqlx, validate_min_hex_prefix_len, RawAmbiguousCandidate,
};
use super::*;
use crate::domain::conversations::{derive_conversation_part_id, parse_id_key_prefix, IdKeyLookup};

pub(super) fn conversation_id_fragment_range(prefix: &str, fragment: &str) -> (String, String) {
    let lower = format!("{prefix}{}", fragment.trim().to_ascii_lowercase());
    // Stable IDs continue with lowercase hex, so `g` is the exclusive prefix-range sentinel.
    let upper = format!("{lower}g");
    (lower, upper)
}

/// Computes the tightest exclusive UTF-8 range `[lower, upper)` for a prefix
/// so SQLite executes an indexed B-Tree `SEARCH` instead of a full-table `LIKE` scan.
/// Returns `None` only when `prefix` is empty or consists solely of `char::MAX`.
pub(crate) fn text_prefix_bounds(prefix: &str) -> Option<(String, String)> {
    if prefix.is_empty() {
        return None;
    }
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let mut code = last as u32;
        while let Some(next_code) = code.checked_add(1) {
            if next_code > char::MAX as u32 {
                break;
            }
            if let Some(next) = char::from_u32(next_code) {
                chars.push(next);
                return Some((prefix.to_string(), chars.into_iter().collect()));
            }
            code = next_code;
        }
    }
    None
}

pub(crate) fn normalize_domain_prefix(domain_prefix: &str, clean: &str) -> String {
    if !clean.is_empty() && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("{domain_prefix}{}", clean.to_ascii_lowercase())
    } else {
        format!("{domain_prefix}{clean}")
    }
}

pub(crate) async fn query_ids_by_prefix_range(
    pool: &SqlitePool,
    table: &str,
    column: &str,
    prefix: &str,
    limit: i64,
) -> StoreResult<Vec<String>> {
    if prefix.is_empty() {
        return Ok(Vec::new());
    }
    match text_prefix_bounds(prefix) {
        Some((lower, upper)) => sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT {column} FROM {table} WHERE {column} >= ?1 AND {column} < ?2 LIMIT ?3"
        )))
        .bind(lower)
        .bind(upper)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external),
        None => sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT {column} FROM {table} WHERE {column} >= ?1 LIMIT ?2"
        )))
        .bind(prefix)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external),
    }
}

pub(crate) async fn query_id_session_pairs_by_prefix_range(
    pool: &SqlitePool,
    table: &str,
    prefix: &str,
    limit: i64,
) -> StoreResult<Vec<(String, String)>> {
    if prefix.is_empty() {
        return Ok(Vec::new());
    }
    match text_prefix_bounds(prefix) {
        Some((lower, upper)) => sqlx::query_as(AssertSqlSafe(format!(
            "SELECT id, session_id FROM {table} WHERE id >= ?1 AND id < ?2 LIMIT ?3"
        )))
        .bind(lower)
        .bind(upper)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external),
        None => sqlx::query_as(AssertSqlSafe(format!(
            "SELECT id, session_id FROM {table} WHERE id >= ?1 LIMIT ?2"
        )))
        .bind(prefix)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external),
    }
}

async fn resolve_entity_id_prefix_indexed(
    pool: &SqlitePool,
    table: &str,
    domain_prefix: &str,
    prefix_or_id: &str,
) -> StoreResult<Vec<String>> {
    let trimmed = prefix_or_id.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let clean = trimmed.strip_prefix(domain_prefix).unwrap_or(trimmed);
    let domain_pattern = normalize_domain_prefix(domain_prefix, clean);
    let mut rows = query_ids_by_prefix_range(pool, table, "id", &domain_pattern, 11).await?;
    if rows.len() < 11 && trimmed != domain_pattern {
        let verbatim_rows = query_ids_by_prefix_range(pool, table, "id", trimmed, 11).await?;
        for id in verbatim_rows {
            if !rows.contains(&id) {
                rows.push(id);
                if rows.len() >= 11 {
                    break;
                }
            }
        }
    }
    Ok(rows)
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
    let fragment = crate::backend::domain::conversation_id_search_fragment(query).ok_or_else(|| {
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
    let rows = resolve_entity_id_prefix_indexed(
        pool,
        "conversation_sessions",
        "conversation-session-",
        prefix_or_id,
    )
    .await?;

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
    let rows = resolve_entity_id_prefix_indexed(
        pool,
        "conversation_turns",
        "conversation-turn-",
        prefix_or_id,
    )
    .await?;

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no turn matches prefix {:?}",
            prefix_or_id
        )));
    }
    if rows.len() > 1 {
        let ids_json = serde_json::to_string(&rows).unwrap_or_else(|_| "[]".to_string());
        let pairs: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, session_id FROM conversation_turns WHERE id IN (SELECT value FROM json_each(?1))",
        )
        .bind(&ids_json)
        .fetch_all(pool)
        .await
        .unwrap_or_default();
        let sess_map: std::collections::HashMap<_, _> = pairs.into_iter().collect();
        let raw_candidates: Vec<RawAmbiguousCandidate> = rows
            .iter()
            .map(|id| RawAmbiguousCandidate {
                kind: "turn".to_string(),
                full_id: id.clone(),
                session_id: sess_map.get(id).cloned().unwrap_or_default(),
                is_web: false,
            })
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, prefix_or_id, &raw_candidates).await);
    }
    Ok(rows[0].clone())
}

pub(super) async fn query_parts_by_id_key(
    pool: &SqlitePool,
    lookup: &IdKeyLookup,
    parts_table: &str,
    turns_table: &str,
) -> StoreResult<Vec<(String, String, i64, Vec<u8>)>> {
    let (clause, low_vec, high_vec) = match lookup {
        IdKeyLookup::Exact(key) => ("p.id_key = ?1", key.to_vec(), None),
        IdKeyLookup::Range {
            low,
            high: Some(high),
        } => (
            "p.id_key >= ?1 AND p.id_key < ?2",
            low.to_vec(),
            Some(high.to_vec()),
        ),
        IdKeyLookup::Range { low, high: None } => ("p.id_key >= ?1", low.to_vec(), None),
    };
    let sql = format!(
        "SELECT t.session_id, p.turn_id, p.part_index, p.id_key FROM {parts_table} p \
         JOIN {turns_table} t ON t.id = p.turn_id \
         WHERE {clause} LIMIT 11"
    );
    let mut q = sqlx::query_as(AssertSqlSafe(sql)).bind(low_vec);
    if let Some(high) = high_vec {
        q = q.bind(high);
    }
    q.fetch_all(pool).await.map_err(StoreError::external)
}

pub async fn resolve_conversation_part_id_prefix_sqlx(
    pool: &SqlitePool,
    prefix_or_id: &str,
) -> StoreResult<String> {
    let trimmed = prefix_or_id.trim();
    validate_min_hex_prefix_len(trimmed)?;

    use crate::backend::domain::IdPrefixEntityKind;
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

    let mut rows: Vec<String> = Vec::new();

    if let Some(parsed) = parse_id_key_prefix(clean_hash) {
        let allow_conversation = explicit_entity_kind.is_none()
            || explicit_entity_kind == Some(IdPrefixEntityKind::Part);
        let allow_web = explicit_entity_kind.is_none()
            || explicit_entity_kind == Some(IdPrefixEntityKind::WebPart);

        if allow_conversation {
            let part_rows = query_parts_by_id_key(
                pool,
                &parsed.lookup,
                "conversation_parts",
                "conversation_turns",
            )
            .await?;
            for (_, turn_id, part_index, id_key) in part_rows {
                let full_id = derive_conversation_part_id(&turn_id, part_index);
                let hash_part = full_id
                    .strip_prefix("conversation-part-")
                    .unwrap_or(&full_id);
                let id_key_hex = id_key
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>();
                if (hash_part.starts_with(&parsed.normalized_hex)
                    || (parsed.normalized_hex.len() <= 16
                        && id_key_hex.starts_with(&parsed.normalized_hex))
                    || full_id.starts_with(trimmed)
                    || full_id == trimmed)
                    && !rows.contains(&full_id)
                {
                    rows.push(full_id);
                }
            }
        }
        if allow_web {
            let web_rows =
                query_parts_by_id_key(pool, &parsed.lookup, "web_record_parts", "web_record_turns")
                    .await?;
            for (_, turn_id, part_index, id_key) in web_rows {
                let full_id = crate::backend::domain::derive_standard_part_id(
                    "web-record-part",
                    &turn_id,
                    part_index,
                );
                let hash_part = full_id.strip_prefix("web-record-part-").unwrap_or(&full_id);
                let id_key_hex = id_key
                    .iter()
                    .map(|b| format!("{:02x}", b))
                    .collect::<String>();
                if (hash_part.starts_with(&parsed.normalized_hex)
                    || (parsed.normalized_hex.len() <= 16
                        && id_key_hex.starts_with(&parsed.normalized_hex))
                    || full_id.starts_with(trimmed)
                    || full_id == trimmed)
                    && !rows.contains(&full_id)
                {
                    rows.push(full_id);
                }
            }
        }

        let triad_candidates = triad_locator::query_triad_parts_by_prefix(
            pool,
            &parsed.normalized_hex,
            allow_conversation,
            allow_web,
        )
        .await?;
        for candidate in triad_candidates {
            if !rows.contains(&candidate.full_id) {
                rows.push(candidate.full_id);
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
            .map(|id| RawAmbiguousCandidate {
                kind: "card".to_string(),
                full_id: id.clone(),
                session_id: String::new(),
                is_web: id.starts_with("web-record-"),
            })
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, prefix_or_id, &raw_candidates).await);
    }
    Ok(rows[0].clone())
}

pub use super::prefixes_any::resolve_any_id_to_session_id_sqlx;
