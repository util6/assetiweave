//! 会话增量同步的纯内部游标载体（#347 / T16）。
//!
//! 历史上「内部同步游标」寄生在被过度暴露的 `conversation_streams` 表里，和来源
//! 启停、路径、展示名等用户可见状态混在一起。本模块把游标下沉到独立的
//! `conversation_sync_cursors` 表：没有任何 `enabled` 语义，只有「上一轮同步跑到
//! 哪里、用什么解析契约跑完的」。
//!
//! 分区键 `stream_key` 沿用今天的分区语义（即原 `conversation_streams.id`）：
//! - 本地适配器：`<adapter_id>-live`
//! - 网页账号绑定：`<site_id>-<account_id>`
//!
//! #347 是 expand 半步：游标表成为同步读路径的唯一真相源，同时**镜像回写**旧表列，
//! 让旧表在下个工单被 DROP 之前仍然对外表现一致（UI / CLI / legacy 迁移路径不变）。

use super::*;
use sqlx::QueryBuilder;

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

/// 游标与契约写入的流定位信息。
#[derive(Debug, Clone, Copy)]
pub struct ConversationStreamRef<'a> {
    pub tenant_id: &'a str,
    pub stream_key: &'a str,
    pub adapter_id: &'a str,
}

impl<'a> ConversationStreamRef<'a> {
    pub fn new(tenant_id: &'a str, stream_key: &'a str, adapter_id: &'a str) -> Self {
        Self {
            tenant_id,
            stream_key,
            adapter_id,
        }
    }
}

/// 一次同步回签的解析与投影语义契约。
#[derive(Debug, Clone, Copy)]
pub struct ConversationSyncContract<'a> {
    pub adapter_content_hash: Option<&'a str>,
    pub card_contract_version: Option<u32>,
    pub payload_policy_version: u32,
    pub projection_version: Option<u32>,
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

    Ok(())
}

/// 只回签解析契约（四个版本列），保留既有水位列。
pub async fn stamp_conversation_sync_contract_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    stream: ConversationStreamRef<'_>,
    contract: ConversationSyncContract<'_>,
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
    .bind(stream.tenant_id)
    .bind(stream.stream_key)
    .bind(stream.adapter_id)
    .bind(contract.adapter_content_hash)
    .bind(contract.card_contract_version.map(i64::from))
    .bind(i64::from(contract.payload_policy_version))
    .bind(contract.projection_version.map(i64::from))
    .bind(&now)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(())
}

pub async fn stamp_conversation_sync_contract_sqlx(
    pool: &SqlitePool,
    stream: ConversationStreamRef<'_>,
    contract: ConversationSyncContract<'_>,
) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool)
        .await
        .map_err(StoreError::external)?;
    stamp_conversation_sync_contract_sqlx_tx(&mut tx, stream, contract).await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

/// 一次同步收尾：水位与契约同时落库，语义上等价于「本轮以这份契约跑完」。
pub async fn record_conversation_sync_completion_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    stream: ConversationStreamRef<'_>,
    synced_at: &str,
    status: &str,
    contract: ConversationSyncContract<'_>,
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
    .bind(stream.tenant_id)
    .bind(stream.stream_key)
    .bind(stream.adapter_id)
    .bind(synced_at)
    .bind(status)
    .bind(contract.adapter_content_hash)
    .bind(contract.card_contract_version.map(i64::from))
    .bind(i64::from(contract.payload_policy_version))
    .bind(contract.projection_version.map(i64::from))
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    Ok(())
}

/// 作用域内最近一次**成功**同步完成时间（`RFC3339` 文本，无记录为 `None`）。
///
/// - `adapter_ids` 由调用方按「已声明启用（`plugin_enablements`）&& 非 web」收敛，
///   本函数只负责 `adapter_id IN (...)` 的行过滤——**不得**把 web 账号游标算进来，
///   网页记录导入同样写 `last_sync_status = 'completed'`（`web_record_repo/import.rs`）。
/// - 状态用白名单 `completed` / `partial_success`：`failed` / `cancelled` / `running`
///   都不能代表"最近一次成功同步"，否则超时中断会污染新鲜度展示。
/// - `last_synced_at` 是 TEXT，历史回填可能混入 `Z` 后缀，因此用
///   `ORDER BY julianday(...)` 而不是字符串 `MAX()` 比较，避免同一时刻错序。
pub async fn latest_successful_conversation_sync_at_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    adapter_ids: &[String],
) -> StoreResult<Option<String>> {
    if adapter_ids.is_empty() {
        return Ok(None);
    }
    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT last_synced_at FROM conversation_sync_cursors WHERE tenant_id = ",
    );
    builder.push_bind(tenant_id.to_string());
    builder.push(
        " AND last_sync_status IN ('completed', 'partial_success') \
         AND last_synced_at IS NOT NULL AND adapter_id IN (",
    );
    let mut separated = builder.separated(", ");
    for adapter_id in adapter_ids {
        separated.push_bind(adapter_id.clone());
    }
    separated.push_unseparated(")");
    builder.push(" ORDER BY julianday(last_synced_at) DESC LIMIT 1");
    builder
        .build_query_scalar::<String>()
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)
}

#[cfg(test)]
#[path = "sync_cursors_tests.rs"]
mod tests;
