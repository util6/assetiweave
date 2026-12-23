use crate::model::{ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState};
use crate::storage::conversation_repo::common::builtin_sources;
use crate::storage::conversation_repo::row_mappers::map_sqlx_conversation_adapter;
use crate::storage::conversation_repo::sql_constants::*;
use crate::storage::conversation_repo::*;
use asset_core::db::codec::{encode_enum, encode_json};
use asset_core::db::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Executor, Sqlite, SqlitePool};

/// Seed the adapters discovered in the managed user directory.
///
/// #195：受管目录是用户可写的位置，磁盘内容本身不携带信任。这里只做两件事：
///
/// - 不存在行：以调用方给出的（未信任）状态插入；
/// - 已存在的「受管目录投影」行（`built_in` 历史行 / `untrusted` 行）：刷新观测字段
///   （版本、`content_hash`、清单与可执行路径等），**绝不覆盖** `trusted_hash`
///   与 `trust_state`，因此每轮引导都不会把磁盘当前内容重新签成受信任 hash。
///
/// 已经由晋升 / 安装 / 注册建立信任的行（`trusted` / `changed`）完全不动：它们的
/// 路径指向不可变快照，不能被可变工作区目录覆盖。
pub async fn seed_discovered_conversation_adapters_sqlx(
    pool: &SqlitePool,
    adapters: Vec<ConversationAdapter>,
) -> StoreResult<()> {
    for adapter in adapters {
        match load_conversation_adapter_sqlx(pool, &adapter.id).await? {
            Some(existing)
                if existing.trust_state != ConversationAdapterTrustState::BuiltIn
                    && existing.trust_state != ConversationAdapterTrustState::Untrusted => {}
            Some(existing) => {
                let observation = refresh_managed_adapter_observation(existing, adapter);
                upsert_conversation_adapter_sqlx(pool, &observation).await?;
            }
            None => upsert_conversation_adapter_sqlx(pool, &adapter).await?,
        }
    }
    seed_builtin_conversation_streams_sqlx(pool).await?;
    Ok(())
}

/// 只给「已投影存在适配器」的内置数据流落库。
///
/// #196 之后二进制不再内嵌官方适配器包，全新安装的受管目录可以是空目录，
/// 此时一条适配器行都没有。指向不存在适配器的数据流永远无法同步，所以数据流
/// 行必须跟着适配器存在性走：适配器在场才物化对应数据流。
///
/// 幂等：已存在的数据流行永不重写，用户的自定义配置在每次引导、重复注册后
/// 都保持原样。返回本次新插入的行数。
pub async fn seed_builtin_conversation_streams_sqlx(pool: &SqlitePool) -> StoreResult<usize> {
    let now = Utc::now().to_rfc3339();
    let mut inserted = 0;
    for stream in builtin_sources(&now) {
        if load_conversation_adapter_sqlx(pool, &stream.adapter_id)
            .await?
            .is_none()
        {
            continue;
        }
        if load_conversation_stream_sqlx(pool, &stream.id)
            .await?
            .is_none()
        {
            upsert_conversation_stream_sqlx(pool, &stream).await?;
            inserted += 1;
        }
    }
    Ok(inserted)
}

/// Merge the freshly observed manifest fields onto an existing managed-directory
/// row while preserving everything that carries trust or user intent.
fn refresh_managed_adapter_observation(
    mut existing: ConversationAdapter,
    observed: ConversationAdapter,
) -> ConversationAdapter {
    existing.name = observed.name;
    existing.version = observed.version;
    existing.manifest_path = observed.manifest_path;
    existing.executable_path = observed.executable_path;
    existing.content_hash = observed.content_hash;
    existing.protocol_version = observed.protocol_version;
    existing.capabilities = observed.capabilities;
    existing.input_kinds = observed.input_kinds;
    existing.card_contract_version = observed.card_contract_version;
    existing.card_kinds = observed.card_kinds;
    existing.projection_version = observed.projection_version;
    existing.app_kind = observed.app_kind;
    existing.updated_at = observed.updated_at;
    // `enabled`, `trusted_hash`, `trust_state`, `created_at` stay untouched.
    existing
}

pub async fn list_conversation_adapters_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<ConversationAdapter>> {
    let rows = sqlx::query(LIST_CONVERSATION_ADAPTERS_SQL)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_sqlx_conversation_adapter).collect()
}

pub async fn upsert_conversation_adapter_sqlx(
    pool: &SqlitePool,
    adapter: &ConversationAdapter,
) -> StoreResult<()> {
    // Fast read-only guard: steady-state startup seeds / path checks skip opening a write
    // transaction altogether when business-visible fields match.
    let preflight = load_conversation_adapter_sqlx(pool, &adapter.id).await?;
    if preflight.is_some() && !adapter_business_state_changed(preflight.as_ref(), adapter) {
        return Ok(());
    }
    // #345: registration / enable-disable / install / version change all funnel
    // through this upsert. Bump `adapters` once per write, in the same
    // transaction, and only when business-visible fields actually moved so
    // idempotent startup seeds and path normalization do not ring the bell.
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let existing = sqlx::query(LOAD_CONVERSATION_ADAPTER_SQL)
        .bind(&adapter.id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_sqlx_conversation_adapter)
        .transpose()?;
    if existing.is_some() && !adapter_business_state_changed(existing.as_ref(), adapter) {
        tx.commit().await.map_err(StoreError::external)?;
        return Ok(());
    }
    upsert_conversation_adapter_with_executor(&mut *tx, adapter).await?;
    asset_core::db::bump_state_revision_sqlx(&mut tx, asset_core::contracts::StateDomain::Adapters)
        .await
        .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

/// Fields that a cross-process reader would act on. Timestamps and observation
/// bookkeeping are deliberately excluded.
fn adapter_business_state_changed(
    existing: Option<&ConversationAdapter>,
    next: &ConversationAdapter,
) -> bool {
    let Some(existing) = existing else {
        return true;
    };
    existing.enabled != next.enabled
        || existing.version != next.version
        || existing.content_hash != next.content_hash
        || existing.trust_state != next.trust_state
        || existing.manifest_path != next.manifest_path
        || existing.executable_path != next.executable_path
        || existing.app_kind != next.app_kind
        || existing.card_contract_version != next.card_contract_version
        || existing.projection_version != next.projection_version
}

pub(super) async fn upsert_conversation_adapter_with_executor<'e, E>(
    executor: E,
    adapter: &ConversationAdapter,
) -> StoreResult<()>
where
    E: Executor<'e, Database = Sqlite>,
{
    sqlx::query(UPSERT_CONVERSATION_ADAPTER_SQL)
        .bind(&adapter.id)
        .bind(&adapter.name)
        .bind(encode_enum(adapter.kind)?)
        .bind(&adapter.version)
        .bind(if adapter.enabled { 1 } else { 0 })
        .bind(&adapter.manifest_path)
        .bind(&adapter.executable_path)
        .bind(&adapter.content_hash)
        .bind(&adapter.trusted_hash)
        .bind(encode_enum(adapter.trust_state)?)
        .bind(adapter.protocol_version.map(i64::from))
        .bind(encode_json(&adapter.capabilities)?)
        .bind(encode_json(&adapter.input_kinds)?)
        .bind(adapter.card_contract_version.map(i64::from))
        .bind(encode_json(&adapter.card_kinds)?)
        .bind(adapter.projection_version.map(i64::from))
        .bind(&adapter.app_kind)
        .bind(&adapter.created_at)
        .bind(&adapter.updated_at)
        .execute(executor)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub(super) async fn upsert_conversation_adapter_tx(
    conn: &mut sqlx::SqliteConnection,
    adapter: &ConversationAdapter,
) -> StoreResult<()> {
    upsert_conversation_adapter_with_executor(conn, adapter).await
}

pub async fn set_app_conversation_adapter_projection_sqlx(
    pool: &SqlitePool,
    adapter_id: &str,
    adapter: Option<&ConversationAdapter>,
) -> StoreResult<()> {
    if let Some(adapter) = adapter {
        return upsert_conversation_adapter_sqlx(pool, adapter).await;
    }

    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM conversation_adapters WHERE id = ?1 AND trust_state != 'built_in' LIMIT 1",
    )
    .bind(adapter_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?;
    if exists.is_none() {
        return Ok(());
    }

    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let deleted = sqlx::query(
        "DELETE FROM conversation_adapters WHERE id = ?1 AND trust_state != 'built_in'",
    )
    .bind(adapter_id)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?
    .rows_affected();
    // #345: dropping an adapter projection is an `adapters` write.
    if deleted > 0 {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Adapters,
        )
        .await
        .map_err(StoreError::external)?;
    }
    tx.commit().await.map_err(StoreError::external)
}

pub async fn delete_conversation_adapter_registration_sqlx(
    pool: &SqlitePool,
    adapter_id: &str,
    package_id: Option<&str>,
) -> StoreResult<Option<ConversationAdapter>> {
    let adapter = load_conversation_adapter_sqlx(pool, adapter_id).await?;
    if let Some(adapter) = adapter.as_ref() {
        if adapter.kind != ConversationAdapterKind::External
            || adapter.trust_state == ConversationAdapterTrustState::BuiltIn
        {
            return Err(StoreError::Validation(
                "only external conversation adapters can be unregistered".to_string(),
            ));
        }
    } else if package_id.is_none() {
        return Err(StoreError::NotFound(format!(
            "conversation adapter not found: {adapter_id}"
        )));
    }
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    if adapter.is_some() {
        sqlx::query(DELETE_CONVERSATION_ADAPTER_SQL)
            .bind(adapter_id)
            .execute(&mut *tx)
            .await
            .map_err(StoreError::external)?;
    }
    if let Some(package_id) = package_id {
        sqlx::query(DELETE_CONVERSATION_ADAPTER_PACKAGE_SQL)
            .bind(package_id)
            .execute(&mut *tx)
            .await
            .map_err(StoreError::external)?;
    }
    // #345: unregister / uninstall is an `adapters` write.
    asset_core::db::bump_state_revision_sqlx(&mut tx, asset_core::contracts::StateDomain::Adapters)
        .await
        .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(adapter)
}

pub async fn load_conversation_adapter_sqlx(
    pool: &SqlitePool,
    adapter_id: &str,
) -> StoreResult<Option<ConversationAdapter>> {
    sqlx::query(LOAD_CONVERSATION_ADAPTER_SQL)
        .bind(adapter_id)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_sqlx_conversation_adapter)
        .transpose()
}
