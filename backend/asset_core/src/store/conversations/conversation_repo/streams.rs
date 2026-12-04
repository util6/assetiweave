use super::*;

pub async fn list_conversation_streams_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<ConversationStream>> {
    let rows = sqlx::query(LIST_CONVERSATION_STREAMS_SQL)
        .bind(tenant_id)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_sqlx_conversation_stream).collect()
}

pub async fn load_conversation_stream_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    stream_id: &str,
) -> StoreResult<Option<ConversationStream>> {
    sqlx::query(LOAD_CONVERSATION_STREAM_SQL)
        .bind(tenant_id)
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
    tenant_id: &str,
    stream: &ConversationStream,
) -> StoreResult<()> {
    sqlx::query(UPSERT_CONVERSATION_STREAM_SQL)
        .bind(tenant_id)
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
pub async fn upsert_conversation_stream_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    stream: &ConversationStream,
) -> StoreResult<()> {
    sqlx::query(UPSERT_CONVERSATION_STREAM_SQL)
        .bind(tenant_id)
        .bind(&stream.id)
        .bind(&stream.adapter_id)
        .bind(&stream.name)
        .bind(encode_enum(stream.kind)?)
        .bind(&stream.location)
        .bind(&stream.config_json)
        .bind(&stream.created_at)
        .bind(&stream.updated_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// 事务内删除数据流，仅在账号显式连带清理历史时使用。
pub async fn delete_conversation_stream_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    stream_id: &str,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM conversation_streams WHERE tenant_id = ?1 AND id = ?2")
        .bind(tenant_id)
        .bind(stream_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}
