//! Collision-aware variable-length short IDs and structured `AMBIGUOUS_ID`
//! candidate builders (#491).
//!
//! Uses SQLite primary-key B-Tree neighbor seeks (`prev_id` / `next_id`) and
//! `id_key` range probes so non-colliding entries stay compact (8 hex chars for
//! sessions/turns, 12 hex chars for cards) while colliding entries automatically
//! extend to the minimal unique prefix.

use std::collections::{BTreeSet, HashMap, HashSet};

use sqlx::{AssertSqlSafe, Row, SqlitePool};

use super::prefixes::query_parts_by_id_key;
use super::triad_locator;
use crate::backend::domain::conversations::{
    compute_minimal_unique_prefixes, conversation_id_fragment_len, conversation_id_hex_digest,
    minimal_unique_prefix_len, parse_id_key_prefix, AmbiguousIdCandidate,
    CARD_SHORT_ID_BASE_LEN, MIN_ID_PREFIX_LEN, SESSION_SHORT_ID_BASE_LEN,
};
use crate::backend::store::{StoreError, StoreResult};

/// Rejects bare or prefixed hex queries shorter than 6 hexadecimal characters.
/// Non-hex legacy identifiers pass through untouched.
pub(crate) fn validate_min_hex_prefix_len(raw: &str) -> StoreResult<()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(StoreError::Validation(
            "identifier cannot be empty".to_string(),
        ));
    }
    let without_node = if let Some(pos) = trimmed.rfind("-node-") {
        if trimmed[pos + 6..].parse::<usize>().is_ok() {
            &trimmed[..pos]
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let clean = strip_entity_prefix(without_node);
    if !clean.is_empty()
        && clean.bytes().all(|b| b.is_ascii_hexdigit())
        && clean.len() < MIN_ID_PREFIX_LEN
    {
        return Err(StoreError::Validation(format!(
            "identifier prefix must be at least {MIN_ID_PREFIX_LEN} hexadecimal characters"
        )));
    }
    Ok(())
}

fn strip_entity_prefix(value: &str) -> &str {
    for prefix in [
        "conversation-session-",
        "web-record-session-",
        "conversation-turn-",
        "conversation-question-",
        "web-record-turn-",
        "web-record-question-",
        "conversation-part-",
        "web-record-part-",
        "session-",
        "turn-",
        "question-",
        "part-",
    ] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return rest;
        }
    }
    value
}

fn sanitize_candidate_title(raw: String) -> Option<String> {
    let single_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if single_line.is_empty() {
        return None;
    }
    let trimmed: String = single_line.chars().take(120).collect();
    Some(trimmed)
}

/// Computes collision-aware short IDs for a batch of canonical IDs in a single
/// SQLite table via PK B-Tree neighbor seeks (`prev_id` and `next_id`).
///
/// Only entries whose `base_len`-char hex prefix actually collides with an
/// adjacent row in the same table (or sibling session table when resolving
/// sessions) extend to the minimal unique prefix.
pub async fn resolve_unique_short_ids_for_table_sqlx(
    pool: &SqlitePool,
    table: &str,
    entity_prefix: &str,
    ids: &[String],
    base_len: usize,
) -> StoreResult<HashMap<String, String>> {
    let mut out = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let unique_ids: Vec<String> = ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let ids_json = serde_json::to_string(&unique_ids).map_err(StoreError::external)?;
    let sql = format!(
        "SELECT t.id, \
                (SELECT p.id FROM {table} p WHERE p.id < t.id ORDER BY p.id DESC LIMIT 1) AS prev_id, \
                (SELECT n.id FROM {table} n WHERE n.id > t.id ORDER BY n.id ASC LIMIT 1) AS next_id \
         FROM {table} t \
         WHERE t.id IN (SELECT value FROM json_each(?1))"
    );
    let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(&ids_json)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;

    let sibling = match table {
        "conversation_sessions" => Some(("web_record_sessions", "web-record-session-")),
        "web_record_sessions" => Some(("conversation_sessions", "conversation-session-")),
        _ => None,
    };

    for (id, prev_id, next_id) in rows {
        let Some(hex) = id.strip_prefix(entity_prefix) else {
            out.insert(id.clone(), conversation_id_fragment_len(&id, base_len));
            continue;
        };
        let mut needed = base_len.min(hex.len());
        for neighbor in [prev_id.as_deref(), next_id.as_deref()].into_iter().flatten() {
            if let Some(n_hex) = neighbor.strip_prefix(entity_prefix) {
                needed = needed.max(minimal_unique_prefix_len(hex, n_hex, base_len));
            }
        }
        // Also guard against rare collisions between conversation_sessions and web_record_sessions
        // when bare short IDs are used in CLI/UI.
        if let Some((sib_table, sib_prefix)) = sibling {
            if hex.len() >= base_len {
                let probe_prefix = format!("{sib_prefix}{}", &hex[..base_len]);
                if let Some((lower, upper)) = super::prefixes::text_prefix_bounds(&probe_prefix) {
                    let sib_sql = format!(
                        "SELECT id FROM {sib_table} WHERE id >= ?1 AND id < ?2 LIMIT 5"
                    );
                    let sib_ids: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sib_sql))
                        .bind(lower)
                        .bind(upper)
                        .fetch_all(pool)
                        .await
                        .map_err(StoreError::external)?;
                    for sid in sib_ids {
                        if let Some(s_hex) = sid.strip_prefix(sib_prefix) {
                            needed = needed.max(minimal_unique_prefix_len(hex, s_hex, base_len));
                        }
                    }
                }
            }
        }
        let short = hex[..needed].to_ascii_lowercase();
        out.insert(id, short);
    }

    // Fallback for any caller-supplied ID not currently persisted in `table`.
    for id in unique_ids {
        out.entry(id.clone())
            .or_insert_with(|| conversation_id_fragment_len(&id, base_len));
    }
    Ok(out)
}

/// Resolves collision-aware short IDs for a batch of cards (default 12 hex chars;
/// extends only when another card in `conversation_parts`, `web_record_parts`, or
/// `conversation_triad_part_keys` shares the same 12-hex prefix).
pub async fn resolve_unique_card_short_ids_sqlx(
    pool: &SqlitePool,
    full_card_ids: &[String],
) -> StoreResult<HashMap<String, String>> {
    let mut out = HashMap::new();
    if full_card_ids.is_empty() {
        return Ok(out);
    }
    let unique_ids: Vec<String> = full_card_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    for full_id in &unique_ids {
        let short = resolve_unique_card_short_id_sqlx(pool, full_id).await?;
        out.insert(full_id.clone(), short);
    }
    Ok(out)
}

pub async fn resolve_unique_card_short_id_sqlx(
    pool: &SqlitePool,
    full_card_id: &str,
) -> StoreResult<String> {
    let Some(target_hex) = conversation_id_hex_digest(full_card_id) else {
        return Ok(conversation_id_fragment_len(
            full_card_id,
            CARD_SHORT_ID_BASE_LEN,
        ));
    };
    let base_hex: String = target_hex.chars().take(CARD_SHORT_ID_BASE_LEN).collect();
    if base_hex.len() < CARD_SHORT_ID_BASE_LEN {
        return Ok(base_hex);
    }
    let Some(parsed) = parse_id_key_prefix(&base_hex) else {
        return Ok(base_hex);
    };

    let mut colliding_hexes = BTreeSet::new();
    colliding_hexes.insert(target_hex.clone());

    for (parts_tbl, turns_tbl, prefix) in [
        ("conversation_parts", "conversation_turns", "conversation-part"),
        ("web_record_parts", "web_record_turns", "web-record-part"),
    ] {
        let matches = query_parts_by_id_key(pool, &parsed.lookup, parts_tbl, turns_tbl).await?;
        for (_, turn_id, part_index, _) in matches {
            let candidate_id =
                crate::backend::domain::derive_standard_part_id(prefix, &turn_id, part_index);
            if let Some(hex) = conversation_id_hex_digest(&candidate_id) {
                if hex.starts_with(&base_hex) {
                    colliding_hexes.insert(hex);
                }
            }
        }
    }

    let triad_matches = triad_locator::query_triad_parts_by_prefix(pool, &base_hex, true, true).await?;
    for candidate in triad_matches {
        if let Some(hex) = conversation_id_hex_digest(&candidate.full_id) {
            if hex.starts_with(&base_hex) {
                colliding_hexes.insert(hex);
            }
        }
    }

    if colliding_hexes.len() <= 1 {
        return Ok(base_hex);
    }
    let mut needed = CARD_SHORT_ID_BASE_LEN.min(target_hex.len());
    for other in &colliding_hexes {
        if other != &target_hex {
            needed = needed.max(minimal_unique_prefix_len(
                &target_hex,
                other,
                CARD_SHORT_ID_BASE_LEN,
            ));
        }
    }
    Ok(target_hex[..needed].to_string())
}

/// Raw candidate passed to [`build_ambiguous_id_error_sqlx`].
#[derive(Debug, Clone)]
pub(crate) struct RawAmbiguousCandidate {
    pub kind: String,
    pub full_id: String,
    pub session_id: String,
    pub is_web: bool,
}

async fn load_session_titles_by_kind(
    pool: &SqlitePool,
    candidates: &[RawAmbiguousCandidate],
) -> HashMap<String, String> {
    let mut session_ids = Vec::new();
    let mut web_ids = Vec::new();
    let mut seen = HashSet::new();
    for c in candidates {
        if c.session_id.is_empty() || !seen.insert((c.is_web, c.session_id.clone())) {
            continue;
        }
        if c.is_web {
            web_ids.push(c.session_id.clone());
        } else {
            session_ids.push(c.session_id.clone());
        }
    }
    let mut titles = HashMap::new();
    for (table, ids) in [
        ("conversation_sessions", session_ids),
        ("web_record_sessions", web_ids),
    ] {
        if ids.is_empty() {
            continue;
        }
        let Ok(ids_json) = serde_json::to_string(&ids) else {
            continue;
        };
        let sql = format!(
            "SELECT id, title FROM {table} WHERE id IN (SELECT value FROM json_each(?1))"
        );
        if let Ok(rows) = sqlx::query(AssertSqlSafe(sql))
            .bind(&ids_json)
            .fetch_all(pool)
            .await
        {
            for row in rows {
                if let (Ok(id), Ok(title)) =
                    (row.try_get::<String, _>("id"), row.try_get::<String, _>("title"))
                {
                    if let Some(clean) = sanitize_candidate_title(title) {
                        titles.insert(id, clean);
                    }
                }
            }
        }
    }
    titles
}

/// Builds a structured [`StoreError::AmbiguousId`] enriched with session titles
/// and pairwise minimal non-colliding prefixes.
pub(crate) async fn build_ambiguous_id_error_sqlx(
    pool: &SqlitePool,
    raw_input: &str,
    raw_candidates: &[RawAmbiguousCandidate],
) -> StoreError {
    let titles = load_session_titles_by_kind(pool, raw_candidates).await;
    let input_hex_len = {
        let stripped = strip_entity_prefix(raw_input.trim());
        let without_node = stripped
            .rfind("-node-")
            .and_then(|pos| stripped[pos + 6..].parse::<usize>().ok().map(|_| &stripped[..pos]))
            .unwrap_or(stripped);
        if without_node.bytes().all(|b| b.is_ascii_hexdigit()) {
            without_node.len()
        } else {
            0
        }
    };
    let all_cards = raw_candidates.iter().all(|c| c.kind == "card");
    let base_floor = if all_cards {
        CARD_SHORT_ID_BASE_LEN
    } else {
        SESSION_SHORT_ID_BASE_LEN
    };
    let min_len = base_floor.max(input_hex_len.saturating_add(1));

    let digests: Vec<String> = raw_candidates
        .iter()
        .map(|c| {
            conversation_id_hex_digest(&c.full_id)
                .unwrap_or_else(|| c.full_id.to_ascii_lowercase())
        })
        .collect();
    let prefixes = compute_minimal_unique_prefixes(&digests, min_len);

    // Count duplicate computed prefixes (can happen only if two different entity
    // kinds somehow share the identical digest). Disambiguate those with kind prefix.
    let mut freq = HashMap::<String, usize>::new();
    for p in &prefixes {
        *freq.entry(p.clone()).or_default() += 1;
    }

    let candidates: Vec<AmbiguousIdCandidate> = raw_candidates
        .iter()
        .zip(prefixes)
        .map(|(raw, pref)| {
            let min_unique_prefix = if freq.get(&pref).copied().unwrap_or(0) > 1 {
                let entity_tag = if raw.is_web {
                    format!("web-record-{}-", raw.kind.replace("card", "part"))
                } else {
                    format!("{}-", raw.kind.replace("card", "part"))
                };
                format!("{entity_tag}{pref}")
            } else {
                pref
            };
            AmbiguousIdCandidate {
                kind: raw.kind.clone(),
                full_id: raw.full_id.clone(),
                min_unique_prefix,
                title: titles.get(&raw.session_id).cloned(),
            }
        })
        .collect();

    let count_label = if candidates.len() > 10 {
        "10+".to_string()
    } else {
        candidates.len().to_string()
    };
    let preview = candidates
        .iter()
        .take(5)
        .map(|c| match c.title.as_deref() {
            Some(title) => format!("{} ({}, {})", c.min_unique_prefix, c.kind, title),
            None => format!("{} ({})", c.min_unique_prefix, c.kind),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let ellipsis = if candidates.len() > 5 { "..." } else { "" };
    let message = format!(
        "ambiguous identifier {:?}: {} items match (candidates: {}{})",
        raw_input, count_label, preview, ellipsis
    );
    StoreError::AmbiguousId {
        input: raw_input.trim().to_string(),
        message,
        candidates,
    }
}

#[cfg(test)]
#[path = "short_id_tests.rs"]
mod tests;
