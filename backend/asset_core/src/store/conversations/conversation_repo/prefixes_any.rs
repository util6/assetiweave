use sqlx::SqlitePool;

use super::prefixes::{
    query_part_index_by_id_key, query_sessions_by_binary_lookup, query_turns_by_id_key,
};
use super::short_id::{
    build_ambiguous_id_error_sqlx, validate_min_hex_prefix_len, RawAmbiguousCandidate,
};
use crate::backend::domain::conversations::id::{
    parse_canonical_session_id_parts, parse_session_id_prefix,
};
use crate::backend::domain::{parse_id_key_prefix, ConversationRecordKind, IdPrefixEntityKind};
use crate::backend::store::conversations::three_tier::{
    resolve_session_row_by_canonical_id, resolve_turn_id_by_key_sqlx,
};
use crate::backend::store::{StoreError, StoreResult};

fn push_unique_session(rows: &mut Vec<(String, String)>, item: (String, String)) {
    if !rows.contains(&item) {
        rows.push(item);
    }
}

pub async fn resolve_any_id_to_session_id_sqlx(
    pool: &SqlitePool,
    any_id: &str,
) -> StoreResult<(ConversationRecordKind, String)> {
    let trimmed = any_id.trim();
    validate_min_hex_prefix_len(trimmed)?;

    let (explicit_kind, clean_hash) =
        if let Some(stripped) = trimmed.strip_prefix("conversation-session-") {
            (Some(IdPrefixEntityKind::Session), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-session-") {
            (Some(IdPrefixEntityKind::WebSession), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("conversation-turn-") {
            (Some(IdPrefixEntityKind::Turn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("conversation-question-") {
            (Some(IdPrefixEntityKind::Turn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-turn-") {
            (Some(IdPrefixEntityKind::WebTurn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-question-") {
            (Some(IdPrefixEntityKind::WebTurn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("conversation-part-") {
            (Some(IdPrefixEntityKind::Part), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-part-") {
            (Some(IdPrefixEntityKind::WebPart), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("session-") {
            (Some(IdPrefixEntityKind::Session), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("turn-") {
            (Some(IdPrefixEntityKind::Turn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("question-") {
            (Some(IdPrefixEntityKind::Turn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("part-") {
            (Some(IdPrefixEntityKind::Part), stripped)
        } else {
            (None, trimmed)
        };

    // Fast exact-ID short-circuit via binary PK / id_key indexes.
    if explicit_kind == Some(IdPrefixEntityKind::Session)
        && parse_canonical_session_id_parts(trimmed).is_some()
    {
        if let Some((_, _, session)) =
            resolve_session_row_by_canonical_id(pool, ConversationRecordKind::Session, trimmed)
                .await?
        {
            return Ok((ConversationRecordKind::Session, session.id));
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebSession)
        && parse_canonical_session_id_parts(trimmed).is_some()
    {
        if let Some((_, _, session)) =
            resolve_session_row_by_canonical_id(pool, ConversationRecordKind::Web, trimmed).await?
        {
            return Ok((ConversationRecordKind::Web, session.id));
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::Turn) && trimmed.len() >= 82 {
        let canonical_tid = trimmed
            .strip_prefix("conversation-question-")
            .map(|s| format!("conversation-turn-{s}"))
            .unwrap_or_else(|| trimmed.to_string());
        if let Some((_, canonical_sid, _)) =
            resolve_turn_id_by_key_sqlx(pool, ConversationRecordKind::Session, &canonical_tid)
                .await?
        {
            return Ok((ConversationRecordKind::Session, canonical_sid));
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebTurn) && trimmed.len() >= 80 {
        let canonical_tid = trimmed
            .strip_prefix("web-record-question-")
            .map(|s| format!("web-record-turn-{s}"))
            .unwrap_or_else(|| trimmed.to_string());
        if let Some((_, canonical_sid, _)) =
            resolve_turn_id_by_key_sqlx(pool, ConversationRecordKind::Web, &canonical_tid).await?
        {
            return Ok((ConversationRecordKind::Web, canonical_sid));
        }
    }

    let allow_cs = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Session);
    let allow_ct = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Turn);
    let allow_ws = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebSession);
    let allow_wt = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebTurn);

    let mut rows: Vec<(String, String)> = Vec::new();

    if let Some((sess_lookup, _, _)) = parse_session_id_prefix(clean_hash) {
        if allow_cs {
            for (_, _, sid) in query_sessions_by_binary_lookup(
                pool,
                ConversationRecordKind::Session,
                &sess_lookup,
                11,
            )
            .await?
            {
                push_unique_session(&mut rows, (sid, "session".to_string()));
            }
        }
        if allow_ws && rows.len() < 11 {
            for (_, _, sid) in
                query_sessions_by_binary_lookup(pool, ConversationRecordKind::Web, &sess_lookup, 11)
                    .await?
            {
                push_unique_session(&mut rows, (sid, "web".to_string()));
            }
        }
    }

    if let Some(parsed) = parse_id_key_prefix(clean_hash) {
        if allow_ct && rows.len() < 11 {
            for (_, sid, _) in query_turns_by_id_key(
                pool,
                ConversationRecordKind::Session,
                &parsed.lookup,
                &parsed.normalized_hex,
                11,
            )
            .await?
            {
                push_unique_session(&mut rows, (sid, "session".to_string()));
            }
        }
        if allow_wt && rows.len() < 11 {
            for (_, sid, _) in query_turns_by_id_key(
                pool,
                ConversationRecordKind::Web,
                &parsed.lookup,
                &parsed.normalized_hex,
                11,
            )
            .await?
            {
                push_unique_session(&mut rows, (sid, "web".to_string()));
            }
        }

        let allow_session_parts =
            explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Part);
        let allow_web_parts =
            explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebPart);

        if allow_session_parts && rows.len() < 11 {
            for (session_id, turn_id, part_index, _) in query_part_index_by_id_key(
                pool,
                ConversationRecordKind::Session,
                &parsed.lookup,
                16,
            )
            .await?
            {
                let full_id = crate::backend::domain::conversations::id::derive_part_id(
                    "conversation-part",
                    &turn_id,
                    part_index,
                );
                let hash_part = full_id
                    .strip_prefix("conversation-part-")
                    .unwrap_or(&full_id);
                if hash_part.starts_with(&parsed.normalized_hex) {
                    push_unique_session(&mut rows, (session_id, "session".to_string()));
                }
            }
        }
        if allow_web_parts && rows.len() < 11 {
            for (session_id, turn_id, part_index, _) in
                query_part_index_by_id_key(pool, ConversationRecordKind::Web, &parsed.lookup, 16)
                    .await?
            {
                let full_id = crate::backend::domain::conversations::id::derive_part_id(
                    "web-record-part",
                    &turn_id,
                    part_index,
                );
                let hash_part = full_id.strip_prefix("web-record-part-").unwrap_or(&full_id);
                if hash_part.starts_with(&parsed.normalized_hex) {
                    push_unique_session(&mut rows, (session_id, "web".to_string()));
                }
            }
        }
    }

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no session or card found matching identifier {:?}",
            any_id
        )));
    }

    if rows.len() > 1 {
        let raw_candidates: Vec<RawAmbiguousCandidate> = rows
            .iter()
            .map(|(sid, kind_str)| RawAmbiguousCandidate {
                kind: "session".to_string(),
                full_id: sid.clone(),
                session_id: sid.clone(),
                is_web: kind_str == "web",
            })
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, any_id, &raw_candidates).await);
    }

    let (session_id, kind_str) = &rows[0];
    let kind = if kind_str == "web" {
        ConversationRecordKind::Web
    } else {
        ConversationRecordKind::Session
    };

    Ok((kind, session_id.clone()))
}
