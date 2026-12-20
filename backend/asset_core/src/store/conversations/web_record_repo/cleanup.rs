use super::*;

pub async fn delete_web_record_session_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    session_id: &str,
) -> StoreResult<()> {
    super::super::conversation_repo::triad_keys::delete_triad_part_keys_for_session_tx(
        tx,
        ConversationRecordKind::Web,
        session_id,
    )
    .await?;
    sqlx::query(
        r#"
        DELETE FROM web_record_parts
        WHERE turn_id IN (
            SELECT id FROM web_record_turns
            WHERE session_id = ?1
        )
        "#,
    )
    .bind(session_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query("DELETE FROM web_record_turns WHERE session_id = ?1")
        .bind(session_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    sqlx::query("DELETE FROM web_record_sessions WHERE id = ?1")
        .bind(session_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    mark_search_index_behind_sqlx_tx(tx).await?;
    Ok(())
}

/// 连带清除某个来源下的全部网页记录（#260 解绑账号的显式清理选项）。
pub async fn purge_web_records_for_source_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    source_id: &str,
) -> StoreResult<()> {
    super::super::conversation_repo::triad_keys::delete_triad_part_keys_for_source_tx(
        tx,
        ConversationRecordKind::Web,
        source_id,
    )
    .await?;
    sqlx::query(
        r#"
        DELETE FROM web_record_parts
        WHERE turn_id IN (
            SELECT t.id
            FROM web_record_turns t
            JOIN web_record_sessions s
              ON s.id = t.session_id
            WHERE s.source_id = ?1
        )
        "#,
    )
    .bind(source_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query(
        r#"
        DELETE FROM web_record_turns
        WHERE session_id IN (
            SELECT id FROM web_record_sessions
            WHERE source_id = ?1
        )
        "#,
    )
    .bind(source_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query("DELETE FROM web_record_sessions WHERE source_id = ?1")
        .bind(source_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    mark_search_index_behind_sqlx_tx(tx).await?;
    Ok(())
}

pub async fn clear_legacy_conversation_records_for_source_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    source_id: &str,
) -> StoreResult<()> {
    super::super::conversation_repo::triad_keys::delete_triad_part_keys_for_source_tx(
        tx,
        ConversationRecordKind::Session,
        source_id,
    )
    .await?;
    sqlx::query(
        r#"
        DELETE FROM conversation_parts
        WHERE turn_id IN (
            SELECT t.id
            FROM conversation_turns t
            JOIN conversation_sessions s ON s.id = t.session_id
            WHERE s.source_id = ?1
        )
        "#,
    )
    .bind(source_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query(
        r#"
        DELETE FROM conversation_turns
        WHERE session_id IN (
            SELECT id FROM conversation_sessions
            WHERE source_id = ?1
        )
        "#,
    )
    .bind(source_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query("DELETE FROM conversation_sessions WHERE source_id = ?1")
        .bind(source_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    mark_search_index_behind_sqlx_tx(tx).await?;
    Ok(())
}

async fn mark_search_index_behind_sqlx_tx(tx: &mut Transaction<'_, Sqlite>) -> StoreResult<()> {
    super::super::conversation_repo::bump_conversation_search_source_revision_sqlx_tx(tx).await?;
    Ok(())
}
