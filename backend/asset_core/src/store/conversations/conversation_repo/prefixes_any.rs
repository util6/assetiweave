use sqlx::SqlitePool;

use super::prefixes::{
    normalize_domain_prefix, query_id_session_pairs_by_prefix_range, query_ids_by_prefix_range,
    query_parts_by_id_key,
};
use crate::backend::domain::{parse_id_key_prefix, ConversationRecordKind, IdPrefixEntityKind};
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
    if trimmed.is_empty() {
        return Err(StoreError::Validation(
            "identifier cannot be empty".to_string(),
        ));
    }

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

    // Fast exact-ID short-circuit: never scan parts/triad when a full canonical ID hits.
    if explicit_kind == Some(IdPrefixEntityKind::Session) && trimmed.len() >= 85 {
        if let Some(id) =
            sqlx::query_scalar::<_, String>("SELECT id FROM conversation_sessions WHERE id = ?1")
                .bind(trimmed)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
        {
            return Ok((ConversationRecordKind::Session, id));
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebSession) && trimmed.len() >= 83 {
        if let Some(id) =
            sqlx::query_scalar::<_, String>("SELECT id FROM web_record_sessions WHERE id = ?1")
                .bind(trimmed)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
        {
            return Ok((ConversationRecordKind::Web, id));
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::Turn) && trimmed.len() >= 82 {
        if let Some(session_id) = sqlx::query_scalar::<_, String>(
            "SELECT session_id FROM conversation_turns WHERE id = ?1",
        )
        .bind(trimmed)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        {
            return Ok((ConversationRecordKind::Session, session_id));
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebTurn) && trimmed.len() >= 80 {
        if let Some(session_id) =
            sqlx::query_scalar::<_, String>("SELECT session_id FROM web_record_turns WHERE id = ?1")
                .bind(trimmed)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
        {
            return Ok((ConversationRecordKind::Web, session_id));
        }
    }

    let allow_cs = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Session);
    let allow_ct = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Turn);
    let allow_ws = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebSession);
    let allow_wt = explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebTurn);

    let mut rows: Vec<(String, String)> = Vec::new();

    if allow_cs {
        let domain = normalize_domain_prefix("conversation-session-", clean_hash);
        for id in query_ids_by_prefix_range(pool, "conversation_sessions", "id", &domain, 11).await?
        {
            push_unique_session(&mut rows, (id, "session".to_string()));
        }
        if rows.len() < 11 && trimmed != domain {
            for id in
                query_ids_by_prefix_range(pool, "conversation_sessions", "id", trimmed, 11).await?
            {
                push_unique_session(&mut rows, (id, "session".to_string()));
            }
        }
    }
    if allow_ct && rows.len() < 11 {
        let domain = normalize_domain_prefix("conversation-turn-", clean_hash);
        for (_, sid) in
            query_id_session_pairs_by_prefix_range(pool, "conversation_turns", &domain, 11).await?
        {
            push_unique_session(&mut rows, (sid, "session".to_string()));
        }
        if rows.len() < 11 && trimmed != domain {
            for (_, sid) in
                query_id_session_pairs_by_prefix_range(pool, "conversation_turns", trimmed, 11)
                    .await?
            {
                push_unique_session(&mut rows, (sid, "session".to_string()));
            }
        }
    }
    if allow_ws && rows.len() < 11 {
        let domain = normalize_domain_prefix("web-record-session-", clean_hash);
        for id in query_ids_by_prefix_range(pool, "web_record_sessions", "id", &domain, 11).await? {
            push_unique_session(&mut rows, (id, "web".to_string()));
        }
        if rows.len() < 11 && trimmed != domain {
            for id in
                query_ids_by_prefix_range(pool, "web_record_sessions", "id", trimmed, 11).await?
            {
                push_unique_session(&mut rows, (id, "web".to_string()));
            }
        }
    }
    if allow_wt && rows.len() < 11 {
        let domain = normalize_domain_prefix("web-record-turn-", clean_hash);
        for (_, sid) in
            query_id_session_pairs_by_prefix_range(pool, "web_record_turns", &domain, 11).await?
        {
            push_unique_session(&mut rows, (sid, "web".to_string()));
        }
        if rows.len() < 11 && trimmed != domain {
            for (_, sid) in
                query_id_session_pairs_by_prefix_range(pool, "web_record_turns", trimmed, 11)
                    .await?
            {
                push_unique_session(&mut rows, (sid, "web".to_string()));
            }
        }
    }

    let allow_session_parts =
        explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::Part);
    let allow_web_parts =
        explicit_kind.is_none() || explicit_kind == Some(IdPrefixEntityKind::WebPart);

    if (allow_session_parts || allow_web_parts) && rows.len() < 11 {
        if let Some(parsed) = parse_id_key_prefix(clean_hash) {
            if allow_session_parts {
                let part_rows = query_parts_by_id_key(
                    pool,
                    &parsed.lookup,
                    "conversation_parts",
                    "conversation_turns",
                )
                .await?;
                for (session_id, _, _, _) in part_rows {
                    push_unique_session(&mut rows, (session_id, "session".to_string()));
                }
            }
            if allow_web_parts {
                let web_part_rows = query_parts_by_id_key(
                    pool,
                    &parsed.lookup,
                    "web_record_parts",
                    "web_record_turns",
                )
                .await?;
                for (session_id, _, _, _) in web_part_rows {
                    push_unique_session(&mut rows, (session_id, "web".to_string()));
                }
            }

            let triad_candidates = super::triad_locator::query_triad_parts_by_prefix(
                pool,
                clean_hash,
                allow_session_parts,
                allow_web_parts,
            )
            .await?;
            for candidate in triad_candidates {
                push_unique_session(
                    &mut rows,
                    (
                        candidate.session_id,
                        if candidate.is_web {
                            "web".to_string()
                        } else {
                            "session".to_string()
                        },
                    ),
                );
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
        let max_display = std::cmp::min(rows.len(), 5);
        let examples = rows[..max_display]
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let indicator = if rows.len() > 5 { "..." } else { "" };
        return Err(StoreError::Conflict(format!(
            "ambiguous identifier {:?}: {} sessions match (e.g. {}{})",
            any_id,
            if rows.len() > 10 {
                "10+".to_string()
            } else {
                rows.len().to_string()
            },
            examples,
            indicator
        )));
    }

    let (session_id, kind_str) = &rows[0];
    let kind = if kind_str == "web" {
        ConversationRecordKind::Web
    } else {
        ConversationRecordKind::Session
    };

    Ok((kind, session_id.clone()))
}
