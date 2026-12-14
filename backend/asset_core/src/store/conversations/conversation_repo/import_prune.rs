use super::*;

pub(super) async fn mark_missing_conversation_sessions_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    source_id: &str,
    incoming_session_ids: &BTreeSet<String>,
    _sync_run_id: &str,
    now: &str,
) -> StoreResult<Vec<String>> {
    let mut changed_session_ids = Vec::new();
    let existing_sessions = sqlx::query_as::<_, (String, i64)>(
        "SELECT id, missing FROM conversation_sessions WHERE source_id = ?1",
    )
    .bind(source_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    for (session_id, missing) in existing_sessions {
        if incoming_session_ids.contains(&session_id) {
            if missing == 0 {
                continue;
            }
            sqlx::query(
                r#"
                UPDATE conversation_sessions
                SET missing = 0
                WHERE id = ?1
                "#,
            )
            .bind(&session_id)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
            changed_session_ids.push(session_id.clone());
            continue;
        }
        if missing != 0 {
            continue;
        }
        sqlx::query(
            r#"
            UPDATE conversation_sessions
            SET missing = 1, imported_at = ?1
            WHERE id = ?2
            "#,
        )
        .bind(now)
        .bind(&session_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
        changed_session_ids.push(session_id);
    }
    Ok(changed_session_ids)
}
