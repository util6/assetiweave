use super::prefixes::{
    query_part_index_by_id_key, query_sessions_by_binary_lookup, query_turns_by_id_key,
};
use super::short_id::{
    build_ambiguous_id_error_sqlx, validate_min_hex_prefix_len, RawAmbiguousCandidate,
};
use crate::model::id::{derive_part_id, parse_canonical_session_id_parts, parse_session_id_prefix};
use crate::model::ConversationRecordKind;
use crate::model::IdPrefixEntityKind;
use crate::storage::three_tier::{
    resolve_session_row_by_canonical_id, resolve_turn_id_by_key_sqlx,
};
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::SqlitePool;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedOutlineTarget {
    Session {
        record_kind: ConversationRecordKind,
        session_id: String,
    },
    Turn {
        record_kind: ConversationRecordKind,
        session_id: String,
        turn_id: String,
    },
    Card {
        record_kind: ConversationRecordKind,
        session_id: String,
        turn_id: String,
        card_id: String,
    },
}

pub async fn resolve_outline_target_sqlx(
    pool: &SqlitePool,
    any_id: &str,
) -> StoreResult<ResolvedOutlineTarget> {
    let trimmed = any_id.trim();
    validate_min_hex_prefix_len(trimmed)?;

    let (explicit_kind, clean_hash) =
        if let Some(stripped) = trimmed.strip_prefix("conversation-session-") {
            (Some(IdPrefixEntityKind::Session), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-session-") {
            (Some(IdPrefixEntityKind::WebSession), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("conversation-turn-") {
            (Some(IdPrefixEntityKind::Turn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-turn-") {
            (Some(IdPrefixEntityKind::WebTurn), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("conversation-part-") {
            (Some(IdPrefixEntityKind::Part), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("web-record-part-") {
            (Some(IdPrefixEntityKind::WebPart), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("session-") {
            (Some(IdPrefixEntityKind::Session), stripped)
        } else if let Some(stripped) = trimmed.strip_prefix("turn-") {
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
            return Ok(ResolvedOutlineTarget::Session {
                record_kind: ConversationRecordKind::Session,
                session_id: session.id,
            });
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebSession)
        && parse_canonical_session_id_parts(trimmed).is_some()
    {
        if let Some((_, _, session)) =
            resolve_session_row_by_canonical_id(pool, ConversationRecordKind::Web, trimmed).await?
        {
            return Ok(ResolvedOutlineTarget::Session {
                record_kind: ConversationRecordKind::Web,
                session_id: session.id,
            });
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::Turn) && trimmed.len() >= 82 {
        if let Some((_, canonical_sid, _)) =
            resolve_turn_id_by_key_sqlx(pool, ConversationRecordKind::Session, trimmed).await?
        {
            return Ok(ResolvedOutlineTarget::Turn {
                record_kind: ConversationRecordKind::Session,
                session_id: canonical_sid,
                turn_id: trimmed.to_string(),
            });
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebTurn) && trimmed.len() >= 80 {
        if let Some((_, canonical_sid, _)) =
            resolve_turn_id_by_key_sqlx(pool, ConversationRecordKind::Web, trimmed).await?
        {
            return Ok(ResolvedOutlineTarget::Turn {
                record_kind: ConversationRecordKind::Web,
                session_id: canonical_sid,
                turn_id: trimmed.to_string(),
            });
        }
    }

    let raw_part_id = super::projection::conversation_part_id_for_block_id(trimmed);
    let allow_cs = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Session);
    let allow_ct = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Turn);
    let allow_ws = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebSession);
    let allow_wt = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebTurn);

    let mut rows: Vec<(String, String, String, String, String)> = Vec::new();

    if let Some((sess_lookup, _, _)) = parse_session_id_prefix(clean_hash) {
        if allow_cs {
            for (_, _, id) in query_sessions_by_binary_lookup(
                pool,
                ConversationRecordKind::Session,
                &sess_lookup,
                11,
            )
            .await?
            {
                rows.push((
                    id.clone(),
                    id,
                    String::new(),
                    "session".to_string(),
                    "session".to_string(),
                ));
            }
        }
        if allow_ws && rows.len() < 11 {
            for (_, _, id) in
                query_sessions_by_binary_lookup(pool, ConversationRecordKind::Web, &sess_lookup, 11)
                    .await?
            {
                rows.push((
                    id.clone(),
                    id,
                    String::new(),
                    "session".to_string(),
                    "web".to_string(),
                ));
            }
        }
    }

    if let Some(parsed) = crate::model::parse_id_key_prefix(trimmed) {
        if allow_ct && rows.len() < 11 {
            for (tid, sid, _) in query_turns_by_id_key(
                pool,
                ConversationRecordKind::Session,
                &parsed.lookup,
                &parsed.normalized_hex,
                11,
            )
            .await?
            {
                rows.push((
                    tid.clone(),
                    sid,
                    tid,
                    "turn".to_string(),
                    "session".to_string(),
                ));
            }
        }
        if allow_wt && rows.len() < 11 {
            for (tid, sid, _) in query_turns_by_id_key(
                pool,
                ConversationRecordKind::Web,
                &parsed.lookup,
                &parsed.normalized_hex,
                11,
            )
            .await?
            {
                rows.push((tid.clone(), sid, tid, "turn".to_string(), "web".to_string()));
            }
        }

        let allow_session_parts = matches!(explicit_kind, Some(IdPrefixEntityKind::Part))
            || (explicit_kind.is_none()
                && matches!(parsed.entity_kind, Some(IdPrefixEntityKind::Part) | None));
        let allow_web_parts = matches!(explicit_kind, Some(IdPrefixEntityKind::WebPart))
            || (explicit_kind.is_none()
                && matches!(parsed.entity_kind, Some(IdPrefixEntityKind::WebPart) | None));

        for (allowed, kind, part_prefix, kind_str) in [
            (
                allow_session_parts,
                ConversationRecordKind::Session,
                "conversation-part",
                "session",
            ),
            (
                allow_web_parts,
                ConversationRecordKind::Web,
                "web-record-part",
                "web",
            ),
        ] {
            if !allowed || rows.len() >= 11 {
                continue;
            }
            let part_matches = query_part_index_by_id_key(pool, kind, &parsed.lookup, 16).await?;
            for (session_id, turn_id, part_index, _) in part_matches {
                let full_id = derive_part_id(part_prefix, &turn_id, part_index);
                let hash_part = full_id
                    .strip_prefix(&format!("{part_prefix}-"))
                    .unwrap_or(&full_id);
                if hash_part.starts_with(&parsed.normalized_hex)
                    || full_id.starts_with(trimmed)
                    || full_id == raw_part_id
                {
                    let candidate_id = if let Some(order) = parsed.node_order {
                        format!("{full_id}-node-{order}")
                    } else {
                        full_id
                    };
                    rows.push((
                        candidate_id,
                        session_id,
                        turn_id,
                        "card".to_string(),
                        kind_str.to_string(),
                    ));
                }
            }
        }
    }

    let mut seen = std::collections::HashSet::new();
    rows.retain(|row| seen.insert(row.clone()));

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no session, turn, or card found matching identifier {:?}",
            any_id
        )));
    }

    if rows.len() > 1 {
        let raw_candidates: Vec<RawAmbiguousCandidate> = rows
            .iter()
            .map(
                |(entity_id, session_id, _, level, kind_str)| RawAmbiguousCandidate {
                    kind: level.clone(),
                    full_id: entity_id.clone(),
                    session_id: session_id.clone(),
                    is_web: kind_str == "web",
                },
            )
            .collect();
        return Err(build_ambiguous_id_error_sqlx(pool, any_id, &raw_candidates).await);
    }

    let (entity_id, session_id, turn_id, level, kind_str) = &rows[0];
    let record_kind = if kind_str == "web" {
        ConversationRecordKind::Web
    } else {
        ConversationRecordKind::Session
    };

    match level.as_str() {
        "session" => Ok(ResolvedOutlineTarget::Session {
            record_kind,
            session_id: entity_id.clone(),
        }),
        "turn" => Ok(ResolvedOutlineTarget::Turn {
            record_kind,
            session_id: session_id.clone(),
            turn_id: entity_id.clone(),
        }),
        _ => Ok(ResolvedOutlineTarget::Card {
            record_kind,
            session_id: session_id.clone(),
            turn_id: turn_id.clone(),
            card_id: entity_id.clone(),
        }),
    }
}
