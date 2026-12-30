use super::*;
use crate::model::ConversationStream;
use asset_core::db::codec::encode_enum;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::SqlitePool;

pub async fn list_conversation_streams_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<ConversationStream>> {
    let rows = sqlx::query(LIST_CONVERSATION_STREAMS_SQL)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_sqlx_conversation_stream).collect()
}

pub async fn load_conversation_stream_sqlx(
    pool: &SqlitePool,
    stream_id: &str,
) -> StoreResult<Option<ConversationStream>> {
    sqlx::query(LOAD_CONVERSATION_STREAM_SQL)
        .bind(stream_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_sqlx_conversation_stream)
        .transpose()
}

pub async fn upsert_conversation_stream_sqlx(
    pool: &SqlitePool,
    stream: &ConversationStream,
) -> StoreResult<()> {
    let usernames = crate::storage::host_os_usernames();
    let username_refs: Vec<&str> = usernames.iter().map(String::as_str).collect();
    crate::model::validate_portable_stream_id_with_os_usernames(&stream.id, &username_refs)
        .map_err(StoreError::Validation)?;
    sqlx::query(UPSERT_CONVERSATION_STREAM_SQL)
        .bind(&stream.id)
        .bind(&stream.adapter_id)
        .bind(&stream.name)
        .bind(encode_enum(stream.kind)?)
        .bind(&stream.location)
        .bind(&stream.config_json)
        .bind(&stream.created_at)
        .bind(&stream.updated_at)
        .execute(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// 事务内写入数据流，供「账号 + 数据流 + 网页配置」的原子创建复用。
///
/// 按 ADR-0025 约定：本裸 `*_tx` 原语不内置 `bump_state_revision_sqlx`，
/// 由事务拥有者在 `commit()` 前统一推进受影响域修订。
pub async fn upsert_conversation_stream_tx(
    conn: &mut sqlx::SqliteConnection,
    stream: &ConversationStream,
    os_usernames: &[&str],
) -> StoreResult<()> {
    crate::model::validate_portable_stream_id_with_os_usernames(&stream.id, os_usernames)
        .map_err(StoreError::Validation)?;
    sqlx::query(UPSERT_CONVERSATION_STREAM_SQL)
        .bind(&stream.id)
        .bind(&stream.adapter_id)
        .bind(&stream.name)
        .bind(encode_enum(stream.kind)?)
        .bind(&stream.location)
        .bind(&stream.config_json)
        .bind(&stream.created_at)
        .bind(&stream.updated_at)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// 事务内删除数据流，仅在账号显式连带清理历史时使用。
pub async fn delete_conversation_stream_tx(
    conn: &mut sqlx::SqliteConnection,
    stream_id: &str,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM conversation_streams WHERE id = ?1")
        .bind(stream_id)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}
