use super::prefixes::{
    normalize_domain_prefix, query_id_session_pairs_by_prefix_range, query_ids_by_prefix_range,
};
use super::*;
use crate::backend::domain::IdPrefixEntityKind;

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

    // Fast exact-ID short-circuit: never scan parts/triad when a full canonical ID hits.
    if explicit_kind == Some(IdPrefixEntityKind::Session) && trimmed.len() >= 85 {
        if let Some(id) =
            sqlx::query_scalar::<_, String>("SELECT id FROM conversation_sessions WHERE id = ?1")
                .bind(trimmed)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
        {
            return Ok(ResolvedOutlineTarget::Session {
                record_kind: ConversationRecordKind::Session,
                session_id: id,
            });
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebSession) && trimmed.len() >= 83 {
        if let Some(id) =
            sqlx::query_scalar::<_, String>("SELECT id FROM web_record_sessions WHERE id = ?1")
                .bind(trimmed)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
        {
            return Ok(ResolvedOutlineTarget::Session {
                record_kind: ConversationRecordKind::Web,
                session_id: id,
            });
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
            return Ok(ResolvedOutlineTarget::Turn {
                record_kind: ConversationRecordKind::Session,
                session_id,
                turn_id: trimmed.to_string(),
            });
        }
    } else if explicit_kind == Some(IdPrefixEntityKind::WebTurn) && trimmed.len() >= 80 {
        if let Some(session_id) =
            sqlx::query_scalar::<_, String>("SELECT session_id FROM web_record_turns WHERE id = ?1")
                .bind(trimmed)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
        {
            return Ok(ResolvedOutlineTarget::Turn {
                record_kind: ConversationRecordKind::Web,
                session_id,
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

    if allow_cs {
        let domain = normalize_domain_prefix("conversation-session-", clean_hash);
        for id in query_ids_by_prefix_range(pool, "conversation_sessions", "id", &domain, 11).await?
        {
            rows.push((
                id.clone(),
                id,
                String::new(),
                "session".to_string(),
                "session".to_string(),
            ));
        }
        if rows.len() < 11 && trimmed != domain {
            for id in
                query_ids_by_prefix_range(pool, "conversation_sessions", "id", trimmed, 11).await?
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
    }
    if allow_ct && rows.len() < 11 {
        let domain = normalize_domain_prefix("conversation-turn-", clean_hash);
        for (tid, sid) in
            query_id_session_pairs_by_prefix_range(pool, "conversation_turns", &domain, 11).await?
        {
            rows.push((tid.clone(), sid, tid, "turn".to_string(), "session".to_string()));
        }
        if rows.len() < 11 && trimmed != domain {
            for (tid, sid) in
                query_id_session_pairs_by_prefix_range(pool, "conversation_turns", trimmed, 11)
                    .await?
            {
                rows.push((tid.clone(), sid, tid, "turn".to_string(), "session".to_string()));
            }
        }
    }
    if allow_ws && rows.len() < 11 {
        let domain = normalize_domain_prefix("web-record-session-", clean_hash);
        for id in query_ids_by_prefix_range(pool, "web_record_sessions", "id", &domain, 11).await? {
            rows.push((
                id.clone(),
                id,
                String::new(),
                "session".to_string(),
                "web".to_string(),
            ));
        }
        if rows.len() < 11 && trimmed != domain {
            for id in
                query_ids_by_prefix_range(pool, "web_record_sessions", "id", trimmed, 11).await?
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
    if allow_wt && rows.len() < 11 {
        let domain = normalize_domain_prefix("web-record-turn-", clean_hash);
        for (tid, sid) in
            query_id_session_pairs_by_prefix_range(pool, "web_record_turns", &domain, 11).await?
        {
            rows.push((tid.clone(), sid, tid, "turn".to_string(), "web".to_string()));
        }
        if rows.len() < 11 && trimmed != domain {
            for (tid, sid) in
                query_id_session_pairs_by_prefix_range(pool, "web_record_turns", trimmed, 11)
                    .await?
            {
                rows.push((tid.clone(), sid, tid, "turn".to_string(), "web".to_string()));
            }
        }
    }

    if let Some(parsed) = crate::backend::domain::parse_id_key_prefix(trimmed) {
        let allow_session_parts = matches!(explicit_kind, Some(IdPrefixEntityKind::Part))
            || (explicit_kind.is_none()
                && matches!(parsed.entity_kind, Some(IdPrefixEntityKind::Part) | None));
        let allow_web_parts = matches!(explicit_kind, Some(IdPrefixEntityKind::WebPart))
            || (explicit_kind.is_none()
                && matches!(parsed.entity_kind, Some(IdPrefixEntityKind::WebPart) | None));

        if allow_session_parts && rows.len() < 11 {
            let part_matches = super::prefixes::query_parts_by_id_key(
                pool,
                &parsed.lookup,
                "conversation_parts",
                "conversation_turns",
            )
            .await?;
            for (session_id, turn_id, part_index, _) in part_matches {
                let full_id =
                    crate::backend::domain::derive_conversation_part_id(&turn_id, part_index);
                let hash_part = full_id
                    .strip_prefix("conversation-part-")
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
                        "session".to_string(),
                    ));
                }
            }
        }

        if allow_web_parts && rows.len() < 11 {
            let web_part_matches = super::prefixes::query_parts_by_id_key(
                pool,
                &parsed.lookup,
                "web_record_parts",
                "web_record_turns",
            )
            .await?;
            for (session_id, turn_id, part_index, _) in web_part_matches {
                let full_id = crate::backend::domain::derive_standard_part_id(
                    "web-record-part",
                    &turn_id,
                    part_index,
                );
                let hash_part = full_id.strip_prefix("web-record-part-").unwrap_or(&full_id);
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
                        "web".to_string(),
                    ));
                }
            }
        }

        if (allow_session_parts || allow_web_parts) && rows.len() < 11 {
            let triad_candidates = triad_locator::query_triad_parts_by_prefix(
                pool,
                &parsed.normalized_hex,
                allow_session_parts,
                allow_web_parts,
            )
            .await?;
            for candidate in triad_candidates {
                let candidate_id = if let Some(order) = parsed.node_order {
                    format!("{}-node-{order}", candidate.full_id)
                } else {
                    candidate.full_id
                };
                let kind_str = if candidate.is_web { "web" } else { "session" };
                rows.push((
                    candidate_id,
                    candidate.session_id,
                    candidate.turn_id,
                    "card".to_string(),
                    kind_str.to_string(),
                ));
            }
        }
    }

    // 同一张卡片可能同时被 `conversation_parts.id_key` 索引与 triad 的
    // `process.items` 命中；两条路径产出的是同一个实体，不能算作歧义。
    // 只有真正不同的实体（不同主键 / 会话 / 轮次）才需要报冲突。
    let mut seen = std::collections::HashSet::new();
    rows.retain(|row| seen.insert(row.clone()));

    if rows.is_empty() {
        return Err(StoreError::NotFound(format!(
            "no session, turn, or card found matching identifier {:?}",
            any_id
        )));
    }

    if rows.len() > 1 {
        let max_display = std::cmp::min(rows.len(), 5);
        let examples = rows[..max_display]
            .iter()
            .map(|(id, _, _, _, _)| id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let indicator = if rows.len() > 5 { "..." } else { "" };
        return Err(StoreError::Conflict(format!(
            "ambiguous identifier {:?}: {} items match (e.g. {}{})",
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
