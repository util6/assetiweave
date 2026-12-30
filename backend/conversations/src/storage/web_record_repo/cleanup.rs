use crate::model::id::parse_canonical_session_id_parts;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;

#[allow(dead_code)]
pub async fn delete_web_record_session_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: &str,
) -> StoreResult<()> {
    let Some((sid_bytes, _)) = parse_canonical_session_id_parts(session_id) else {
        return Ok(());
    };
    // `ON DELETE CASCADE` removes `web_record_turns`, `*_turn_qa`, `*_turn_docs`,
    // `*_part_index`, and `*_translations`.
    sqlx::query("DELETE FROM web_record_sessions WHERE session_id = ?1")
        .bind(sid_bytes.as_slice())
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    mark_search_index_behind_sqlx_tx(conn).await?;
    Ok(())
}

/// 连带清除某个来源下的全部网页记录（#260 解绑账号的显式清理选项）。
pub async fn purge_web_records_for_source_tx(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM web_record_sessions WHERE source_id = ?1")
        .bind(source_id)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    mark_search_index_behind_sqlx_tx(conn).await?;
    Ok(())
}

pub async fn clear_legacy_conversation_records_for_source_tx(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM conversation_sessions WHERE source_id = ?1")
        .bind(source_id)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    mark_search_index_behind_sqlx_tx(conn).await?;
    Ok(())
}

async fn mark_search_index_behind_sqlx_tx(conn: &mut sqlx::SqliteConnection) -> StoreResult<()> {
    crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(conn).await?;
    Ok(())
}
