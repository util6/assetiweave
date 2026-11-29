use super::*;

pub async fn list_conversation_turn_details_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_id: &str,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationTurnDetail>> {
    let needle = normalize_query(query);
    let details =
        load_conversation_turn_details_for_session_sqlx(pool, tenant_id, session_id).await?;
    Ok(details
        .into_iter()
        .filter(|detail| {
            needle.as_ref().is_none_or(|needle| {
                std::iter::once(detail.turn.title.clone().unwrap_or_default())
                    .chain(std::iter::once(detail.turn.prompt.clone()))
                    .chain(
                        detail
                            .projected_content_nodes
                            .iter()
                            .map(|node| node.content.clone()),
                    )
                    .collect::<Vec<_>>()
                    .join("\n")
                    .to_lowercase()
                    .contains(needle)
            })
        })
        .skip(offset)
        .take(limit)
        .collect())
}

/// 单轮次详情：纯函数折叠 + 投影，完全解耦已删除的持久化 question 列与跳转表。
pub async fn load_conversation_turn_detail_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    turn_id: &str,
) -> StoreResult<ConversationTurnDetail> {
    let candidates = turn_lookup_candidates(turn_id);

    // Try finding in conversation_turns
    for candidate in &candidates {
        if let Some(session_id) = sqlx::query_scalar::<_, String>(
            "SELECT session_id FROM conversation_turns WHERE tenant_id = ?1 AND id = ?2 LIMIT 1",
        )
        .bind(tenant_id)
        .bind(candidate)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        {
            let details =
                load_conversation_turn_details_for_session_sqlx(pool, tenant_id, &session_id)
                    .await?;
            if let Some(detail) = details
                .into_iter()
                .find(|detail| candidates.contains(&detail.turn.id))
            {
                return Ok(detail);
            }
        }
    }

    // Try finding in web_record_turns
    for candidate in &candidates {
        if let Some(session_id) = sqlx::query_scalar::<_, String>(
            "SELECT session_id FROM web_record_turns WHERE tenant_id = ?1 AND id = ?2 LIMIT 1",
        )
        .bind(tenant_id)
        .bind(candidate)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        {
            let session_detail = crate::backend::store::load_web_record_session_detail_sqlx(
                pool,
                tenant_id,
                &session_id,
            )
            .await?;
            if let Some(detail) = session_detail
                .turns
                .into_iter()
                .find(|detail| candidates.contains(&detail.turn.id))
            {
                return Ok(detail);
            }
        }
    }

    Err(StoreError::NotFound(format!(
        "conversation turn not found: {turn_id}"
    )))
}

/// 轮次定位候选：新契约直接给 `turn_id`；历史书签可能仍携带旧 `-question-` 标识。
fn turn_lookup_candidates(turn_id: &str) -> Vec<String> {
    let mut candidates = vec![turn_id.to_string()];
    if let Some(suffix) = turn_id.strip_prefix("conversation-question-") {
        candidates.push(format!("conversation-turn-{suffix}"));
    }
    if let Some(suffix) = turn_id.strip_prefix("web-record-question-") {
        candidates.push(format!("web-record-turn-{suffix}"));
    }
    candidates
}
