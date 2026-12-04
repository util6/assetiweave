//! 会话增量同步的纯内部游标载体（#347 / T16）。
//!
//! 历史上「内部同步游标」寄生在被过度暴露的 `conversation_sources` 表里，和来源
//! 启停、路径、展示名等用户可见状态混在一起。本模块把游标下沉到独立的
//! `conversation_sync_cursors` 表：没有任何 `enabled` 语义，只有「上一轮同步跑到
//! 哪里、用什么解析契约跑完的」。
//!
//! 分区键 `stream_key` 沿用今天的分区语义（即原 `conversation_sources.id`）：
//! - 本地适配器：`<adapter_id>-live`
//! - 网页账号绑定：`<site_id>-<account_id>`
//!
//! #347 是 expand 半步：游标表成为同步读路径的唯一真相源，同时**镜像回写**旧表列，
//! 让旧表在下个工单被 DROP 之前仍然对外表现一致（UI / CLI / legacy 迁移路径不变）。

use super::*;

/// 一个同步流（= 一个数据源）的游标。
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ConversationSyncCursor {
    pub tenant_id: String,
    pub stream_key: String,
    pub adapter_id: String,
    pub last_synced_at: Option<String>,
    pub last_sync_status: Option<String>,
    pub synced_adapter_hash: Option<String>,
    pub synced_card_contract_version: Option<i64>,
    pub synced_payload_policy_version: Option<i64>,
    pub synced_projection_version: Option<i64>,
    pub updated_at: String,
}

const LOAD_CURSOR_SQL: &str = r#"
    SELECT tenant_id, stream_key, adapter_id,
           last_synced_at, last_sync_status,
           synced_adapter_hash, synced_card_contract_version,
           synced_payload_policy_version, synced_projection_version,
           updated_at
    FROM conversation_sync_cursors
    WHERE tenant_id = ?1 AND stream_key = ?2
    "#;

pub async fn load_conversation_sync_cursor_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    stream_key: &str,
) -> StoreResult<Option<ConversationSyncCursor>> {
    sqlx::query_as::<_, ConversationSyncCursor>(LOAD_CURSOR_SQL)
        .bind(tenant_id)
        .bind(stream_key)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)
}

/// 只推进水位（`last_synced_at` / `last_sync_status`），保留既有契约列。
pub async fn record_conversation_sync_watermark_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    stream_key: &str,
    adapter_id: &str,
    synced_at: &str,
    status: &str,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO conversation_sync_cursors (
            tenant_id, stream_key, adapter_id,
            last_synced_at, last_sync_status, updated_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?4)
        ON CONFLICT(tenant_id, stream_key) DO UPDATE SET
            adapter_id = excluded.adapter_id,
            last_synced_at = excluded.last_synced_at,
            last_sync_status = excluded.last_sync_status,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(stream_key)
    .bind(adapter_id)
    .bind(synced_at)
    .bind(status)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    sqlx::query(
        r#"
        UPDATE conversation_sources
        SET last_synced_at = ?1, last_sync_status = ?2, updated_at = ?1
        WHERE tenant_id = ?3 AND id = ?4
        "#,
    )
    .bind(synced_at)
    .bind(status)
    .bind(tenant_id)
    .bind(stream_key)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(())
}

/// 只回签解析契约（四个版本列），保留既有水位列。
#[allow(clippy::too_many_arguments)]
pub async fn stamp_conversation_sync_contract_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    stream_key: &str,
    adapter_id: &str,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO conversation_sync_cursors (
            tenant_id, stream_key, adapter_id,
            synced_adapter_hash, synced_card_contract_version,
            synced_payload_policy_version, synced_projection_version,
            updated_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ON CONFLICT(tenant_id, stream_key) DO UPDATE SET
            adapter_id = excluded.adapter_id,
            synced_adapter_hash = excluded.synced_adapter_hash,
            synced_card_contract_version = excluded.synced_card_contract_version,
            synced_payload_policy_version = excluded.synced_payload_policy_version,
            synced_projection_version = excluded.synced_projection_version,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(stream_key)
    .bind(adapter_id)
    .bind(adapter_content_hash)
    .bind(card_contract_version.map(i64::from))
    .bind(i64::from(payload_policy_version))
    .bind(projection_version.map(i64::from))
    .bind(&now)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    // 旧表契约列刻意不推进 `updated_at`：历史回签行为就是静默更新，保持逐字一致。
    sqlx::query(
        r#"
        UPDATE conversation_sources
        SET synced_adapter_hash = ?1,
            synced_card_contract_version = ?2,
            synced_payload_policy_version = ?3,
            synced_projection_version = ?4
        WHERE tenant_id = ?5 AND id = ?6
        "#,
    )
    .bind(adapter_content_hash)
    .bind(card_contract_version.map(i64::from))
    .bind(i64::from(payload_policy_version))
    .bind(projection_version.map(i64::from))
    .bind(tenant_id)
    .bind(stream_key)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn stamp_conversation_sync_contract_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    stream_key: &str,
    adapter_id: &str,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool)
        .await
        .map_err(StoreError::external)?;
    stamp_conversation_sync_contract_sqlx_tx(
        &mut tx,
        tenant_id,
        stream_key,
        adapter_id,
        adapter_content_hash,
        card_contract_version,
        payload_policy_version,
        projection_version,
    )
    .await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

/// 一次同步收尾：水位与契约同时落库，语义上等价于「本轮以这份契约跑完」。
#[allow(clippy::too_many_arguments)]
pub async fn record_conversation_sync_completion_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    stream_key: &str,
    adapter_id: &str,
    synced_at: &str,
    status: &str,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO conversation_sync_cursors (
            tenant_id, stream_key, adapter_id,
            last_synced_at, last_sync_status,
            synced_adapter_hash, synced_card_contract_version,
            synced_payload_policy_version, synced_projection_version,
            updated_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?4)
        ON CONFLICT(tenant_id, stream_key) DO UPDATE SET
            adapter_id = excluded.adapter_id,
            last_synced_at = excluded.last_synced_at,
            last_sync_status = excluded.last_sync_status,
            synced_adapter_hash = excluded.synced_adapter_hash,
            synced_card_contract_version = excluded.synced_card_contract_version,
            synced_payload_policy_version = excluded.synced_payload_policy_version,
            synced_projection_version = excluded.synced_projection_version,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(stream_key)
    .bind(adapter_id)
    .bind(synced_at)
    .bind(status)
    .bind(adapter_content_hash)
    .bind(card_contract_version.map(i64::from))
    .bind(i64::from(payload_policy_version))
    .bind(projection_version.map(i64::from))
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    sqlx::query(
        r#"
        UPDATE conversation_sources
        SET last_synced_at = ?1, last_sync_status = ?2, updated_at = ?1,
            synced_adapter_hash = ?3,
            synced_card_contract_version = ?4,
            synced_payload_policy_version = ?5,
            synced_projection_version = ?6
        WHERE tenant_id = ?7 AND id = ?8
        "#,
    )
    .bind(synced_at)
    .bind(status)
    .bind(adapter_content_hash)
    .bind(card_contract_version.map(i64::from))
    .bind(i64::from(payload_policy_version))
    .bind(projection_version.map(i64::from))
    .bind(tenant_id)
    .bind(stream_key)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(())
}

#[cfg(test)]
#[path = "sync_cursors_tests.rs"]
mod tests;
