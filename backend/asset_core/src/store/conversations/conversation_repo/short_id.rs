//! Collision-aware variable-length short IDs and structured `AMBIGUOUS_ID`
//! candidate builders (#491, #492).
//!
//! Uses SQLite binary primary-key B-Tree neighbor seeks (`session_id BLOB(16)`),
//! `idx_*_turns_id_key` seeks (`id_key BLOB(8)`), and clustered `*_part_index`
//! probes so non-colliding entries stay compact (8 hex chars for sessions/turns,
//! 12 hex chars for cards) while colliding entries extend to the minimal unique prefix.

use std::collections::{BTreeSet, HashMap, HashSet};

use sqlx::{AssertSqlSafe, Row, Sqlite, SqlitePool};

use super::prefixes::{query_part_index_by_id_key, query_sessions_by_binary_lookup};
use crate::backend::domain::conversations::id::{
    derive_part_id, derive_turn_id, derive_turn_id_key, format_canonical_session_id,
    parse_canonical_session_id_parts, parse_session_id_prefix, SessionIdBytes, SessionIdTail,
};
use crate::backend::domain::conversations::{
    compute_minimal_unique_prefixes, conversation_id_fragment_len, conversation_id_hex_digest,
    minimal_unique_prefix_len, parse_id_key_prefix, AmbiguousIdCandidate, ConversationRecordKind,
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

async fn resolve_session_short_ids_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    ids: &[String],
    base_len: usize,
) -> StoreResult<HashMap<String, String>> {
    let mut out = HashMap::new();
    let table = match kind {
        ConversationRecordKind::Session => "conversation_sessions",
        ConversationRecordKind::Web => "web_record_sessions",
    };
    let sibling_kind = match kind {
        ConversationRecordKind::Session => ConversationRecordKind::Web,
        ConversationRecordKind::Web => ConversationRecordKind::Session,
    };

    let mut targets: Vec<(SessionIdBytes, String)> = Vec::new();
    let mut seen = HashSet::new();
    for id in ids {
        if let Some((head, _)) = parse_canonical_session_id_parts(id) {
            if seen.insert(head) {
                targets.push((head, id.clone()));
            }
        }
    }
    for chunk in targets.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT t.session_id, t.id_hash_tail, \
                    (SELECT p.session_id FROM {table} p WHERE p.session_id < t.session_id ORDER BY p.session_id DESC LIMIT 1) AS prev_sid, \
                    (SELECT p.id_hash_tail FROM {table} p WHERE p.session_id < t.session_id ORDER BY p.session_id DESC LIMIT 1) AS prev_tail, \
                    (SELECT n.session_id FROM {table} n WHERE n.session_id > t.session_id ORDER BY n.session_id ASC LIMIT 1) AS next_sid, \
                    (SELECT n.id_hash_tail FROM {table} n WHERE n.session_id > t.session_id ORDER BY n.session_id ASC LIMIT 1) AS next_tail \
             FROM {table} t WHERE t.session_id IN ("
        ));
        let mut sep = qb.separated(", ");
        for (head, _) in chunk {
            sep.push_bind(head.as_slice());
        }
        sep.push_unseparated(")");
        let rows = qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?;
        for row in rows {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
            let (Ok(head), Ok(tail)) = (
                SessionIdBytes::try_from(sid_vec.as_slice()),
                SessionIdTail::try_from(tail_vec.as_slice()),
            ) else {
                continue;
            };
            let canonical = format_canonical_session_id(kind, &head, &tail);
            let hex = conversation_id_hex_digest(&canonical).unwrap_or_default();
            let mut needed = base_len.min(hex.len());

            for (sid_col, tail_col) in [("prev_sid", "prev_tail"), ("next_sid", "next_tail")] {
                let n_sid: Option<Vec<u8>> = row.try_get(sid_col).map_err(StoreError::external)?;
                let n_tail: Option<Vec<u8>> =
                    row.try_get(tail_col).map_err(StoreError::external)?;
                if let (Some(sv), Some(tv)) = (n_sid, n_tail) {
                    if let (Ok(nh), Ok(nt)) = (
                        SessionIdBytes::try_from(sv.as_slice()),
                        SessionIdTail::try_from(tv.as_slice()),
                    ) {
                        let n_hex = format!(
                            "{}{}",
                            crate::backend::domain::conversations::id::encode_hex(&nh),
                            crate::backend::domain::conversations::id::encode_hex(&nt)
                        );
                        needed = needed.max(minimal_unique_prefix_len(&hex, &n_hex, base_len));
                    }
                }
            }

            if hex.len() >= base_len {
                if let Some((sib_lookup, _, _)) = parse_session_id_prefix(&hex[..base_len]) {
                    for (_, _, sib_canonical) in
                        query_sessions_by_binary_lookup(pool, sibling_kind, &sib_lookup, 5).await?
                    {
                        if let Some(s_hex) = conversation_id_hex_digest(&sib_canonical) {
                            needed = needed.max(minimal_unique_prefix_len(&hex, &s_hex, base_len));
                        }
                    }
                }
            }
            out.insert(canonical, hex[..needed].to_ascii_lowercase());
        }
    }

    for id in ids {
        out.entry(id.clone())
            .or_insert_with(|| conversation_id_fragment_len(id, base_len));
    }
    Ok(out)
}

async fn resolve_turn_short_ids_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    ids: &[String],
    base_len: usize,
) -> StoreResult<HashMap<String, String>> {
    let mut out = HashMap::new();
    let (turns_table, sessions_table, turn_prefix) = match kind {
        ConversationRecordKind::Session => (
            "conversation_turns",
            "conversation_sessions",
            "conversation-turn",
        ),
        ConversationRecordKind::Web => {
            ("web_record_turns", "web_record_sessions", "web-record-turn")
        }
    };
    for full_id in ids {
        let Some(target_hex) = conversation_id_hex_digest(full_id) else {
            out.insert(
                full_id.clone(),
                conversation_id_fragment_len(full_id, base_len),
            );
            continue;
        };
        let Some(id_key) = derive_turn_id_key(full_id) else {
            out.insert(
                full_id.clone(),
                conversation_id_fragment_len(full_id, base_len),
            );
            continue;
        };
        let sql = format!(
            "SELECT t.session_id, s.id_hash_tail, t.turn_index FROM ( \
                SELECT session_id, turn_index FROM {turns_table} WHERE id_key = ?1 \
                UNION ALL \
                SELECT session_id, turn_index FROM ( \
                    SELECT session_id, turn_index FROM {turns_table} WHERE id_key < ?1 ORDER BY id_key DESC LIMIT 1 \
                ) \
                UNION ALL \
                SELECT session_id, turn_index FROM ( \
                    SELECT session_id, turn_index FROM {turns_table} WHERE id_key > ?1 ORDER BY id_key ASC LIMIT 1 \
                ) \
             ) t JOIN {sessions_table} s ON s.session_id = t.session_id"
        );
        let rows = sqlx::query(AssertSqlSafe(sql))
            .bind(id_key.as_slice())
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?;
        let mut needed = base_len.min(target_hex.len());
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
            let canonical_sid = format_canonical_session_id(kind, &head, &tail);
            let candidate_tid = derive_turn_id(turn_prefix, &canonical_sid, turn_index);
            if candidate_tid != *full_id {
                if let Some(other_hex) = conversation_id_hex_digest(&candidate_tid) {
                    needed =
                        needed.max(minimal_unique_prefix_len(&target_hex, &other_hex, base_len));
                }
            }
        }
        out.insert(full_id.clone(), target_hex[..needed].to_ascii_lowercase());
    }
    Ok(out)
}

/// Computes collision-aware short IDs for a batch of canonical IDs in a single
/// SQLite table via binary PK / `id_key` neighbor seeks.
pub async fn resolve_unique_short_ids_for_table_sqlx(
    pool: &SqlitePool,
    table: &str,
    _entity_prefix: &str,
    ids: &[String],
    base_len: usize,
) -> StoreResult<HashMap<String, String>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let unique_ids: Vec<String> = ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    match table {
        "conversation_sessions" => {
            resolve_session_short_ids_sqlx(
                pool,
                ConversationRecordKind::Session,
                &unique_ids,
                base_len,
            )
            .await
        }
        "web_record_sessions" => {
            resolve_session_short_ids_sqlx(pool, ConversationRecordKind::Web, &unique_ids, base_len)
                .await
        }
        "conversation_turns" => {
            resolve_turn_short_ids_sqlx(
                pool,
                ConversationRecordKind::Session,
                &unique_ids,
                base_len,
            )
            .await
        }
        "web_record_turns" => {
            resolve_turn_short_ids_sqlx(pool, ConversationRecordKind::Web, &unique_ids, base_len)
                .await
        }
        _ => Ok(unique_ids
            .into_iter()
            .map(|id| {
                let short = conversation_id_fragment_len(&id, base_len);
                (id, short)
            })
            .collect()),
    }
}

/// Resolves collision-aware short IDs for a batch of cards (default 12 hex chars;
/// extends only when another card in `conversation_part_index` or
/// `web_record_part_index` shares the same 12-hex prefix).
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

    for (kind, prefix) in [
        (ConversationRecordKind::Session, "conversation-part"),
        (ConversationRecordKind::Web, "web-record-part"),
    ] {
        let matches = query_part_index_by_id_key(pool, kind, &parsed.lookup, 32).await?;
        for (_, turn_id, part_index, _) in matches {
            let candidate_id = derive_part_id(prefix, &turn_id, part_index);
            if let Some(hex) = conversation_id_hex_digest(&candidate_id) {
                if hex.starts_with(&base_hex) {
                    colliding_hexes.insert(hex);
                }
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
    let mut session_ids: Vec<(SessionIdBytes, String)> = Vec::new();
    let mut web_ids: Vec<(SessionIdBytes, String)> = Vec::new();
    let mut seen = HashSet::new();
    for c in candidates {
        if c.session_id.is_empty() || !seen.insert((c.is_web, c.session_id.clone())) {
            continue;
        }
        let Some((head, _)) = parse_canonical_session_id_parts(&c.session_id) else {
            continue;
        };
        if c.is_web {
            web_ids.push((head, c.session_id.clone()));
        } else {
            session_ids.push((head, c.session_id.clone()));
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
        let by_bytes: HashMap<SessionIdBytes, String> = ids.iter().cloned().collect();
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, title FROM {table} WHERE session_id IN ("
        ));
        let mut sep = qb.separated(", ");
        for (head, _) in &ids {
            sep.push_bind(head.as_slice());
        }
        sep.push_unseparated(")");
        if let Ok(rows) = qb.build().fetch_all(pool).await {
            for row in rows {
                if let (Ok(sid_vec), Ok(title)) = (
                    row.try_get::<Vec<u8>, _>("session_id"),
                    row.try_get::<String, _>("title"),
                ) {
                    if let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) {
                        if let (Some(canonical), Some(clean)) =
                            (by_bytes.get(&head), sanitize_candidate_title(title))
                        {
                            titles.insert(canonical.clone(), clean);
                        }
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
            .and_then(|pos| {
                stripped[pos + 6..]
                    .parse::<usize>()
                    .ok()
                    .map(|_| &stripped[..pos])
            })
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
            conversation_id_hex_digest(&c.full_id).unwrap_or_else(|| c.full_id.to_ascii_lowercase())
        })
        .collect();
    let prefixes = compute_minimal_unique_prefixes(&digests, min_len);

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
