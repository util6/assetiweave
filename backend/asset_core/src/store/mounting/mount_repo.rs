use crate::backend::domain::{AssetMount, DeploymentStrategy};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{sqlite::SqliteRow, Row as SqlxRow, Sqlite, SqlitePool, Transaction};

use super::sql;

pub async fn load_asset_mounts_sqlx(
    pool: &SqlitePool,
    asset_id: Option<&str>,
) -> StoreResult<Vec<AssetMount>> {
    let rows = sqlx::query(sql::LIST_ASSET_MOUNTS)
        .bind(asset_id)
        .fetch_all(pool)
        .await?;

    rows.iter().map(map_sqlx_mount).collect()
}

pub async fn load_enabled_asset_mounts_sqlx(
    pool: &SqlitePool,
    profile_id: Option<&str>,
) -> StoreResult<Vec<AssetMount>> {
    let rows = sqlx::query(sql::LIST_ENABLED_ASSET_MOUNTS)
        .bind(profile_id)
        .fetch_all(pool)
        .await?;

    rows.iter().map(map_sqlx_mount).collect()
}

pub async fn set_asset_mount_sqlx(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
    enabled: bool,
    strategy: DeploymentStrategy,
) -> StoreResult<AssetMount> {
    // #345 / ADR-0028: mount intent changes are `skills` writes; the bump shares
    // this transaction so a failed write cannot advance the revision.
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let mount = set_asset_mount_tx(&mut tx, asset_id, profile_id, enabled, strategy).await?;
    tx.commit().await?;
    Ok(mount)
}

pub async fn persist_verified_mount_sqlx(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
    strategy: DeploymentStrategy,
) -> StoreResult<AssetMount> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let mount = set_asset_mount_tx(&mut tx, asset_id, profile_id, true, strategy).await?;
    tx.commit().await?;
    Ok(mount)
}

pub async fn persist_verified_unmount_sqlx(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
    strategy: DeploymentStrategy,
) -> StoreResult<AssetMount> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let mount = set_asset_mount_tx(&mut tx, asset_id, profile_id, false, strategy).await?;
    tx.commit().await?;
    Ok(mount)
}

#[derive(Debug, Clone)]
pub struct BatchAssetMountWrite {
    pub asset_id: String,
    pub profile_id: String,
    pub enabled: bool,
    pub fallback_strategy: DeploymentStrategy,
}

pub async fn set_asset_mounts_batch_sqlx(
    pool: &SqlitePool,
    writes: &[BatchAssetMountWrite],
    reconciled_targets: &[(&str, &str)],
) -> StoreResult<Vec<AssetMount>> {
    if writes.is_empty() && reconciled_targets.is_empty() {
        return Ok(Vec::new());
    }

    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let mut persisted = Vec::with_capacity(writes.len());
    for write in writes {
        let mount = upsert_asset_mount_row_tx(
            &mut tx,
            &write.asset_id,
            &write.profile_id,
            write.enabled,
            write.fallback_strategy,
        )
        .await?;
        persisted.push(mount);
    }

    if !reconciled_targets.is_empty() {
        let now = Utc::now().to_rfc3339();
        for (target_id, status) in reconciled_targets {
            sqlx::query(sql::UPDATE_TARGET_RECONCILE_STATUS)
                .bind(target_id)
                .bind(&now)
                .bind(status)
                .execute(&mut *tx)
                .await?;
        }
    }

    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::Skills,
    )
    .await?;
    tx.commit().await?;
    Ok(persisted)
}

async fn load_asset_mount_tx(
    tx: &mut Transaction<'_, Sqlite>,
    asset_id: &str,
    profile_id: &str,
) -> StoreResult<Option<AssetMount>> {
    sqlx::query(sql::GET_ASSET_MOUNT)
        .bind(asset_id)
        .bind(profile_id)
        .fetch_optional(&mut **tx)
        .await?
        .map(|row| map_sqlx_mount(&row))
        .transpose()
}

async fn set_asset_mount_tx(
    tx: &mut Transaction<'_, Sqlite>,
    asset_id: &str,
    profile_id: &str,
    enabled: bool,
    fallback_strategy: DeploymentStrategy,
) -> StoreResult<AssetMount> {
    let mount = upsert_asset_mount_row_tx(tx, asset_id, profile_id, enabled, fallback_strategy).await?;
    crate::backend::store::bump_state_revision_sqlx(
        tx,
        crate::backend::domain::StateDomain::Skills,
    )
    .await?;
    Ok(mount)
}

async fn upsert_asset_mount_row_tx(
    tx: &mut Transaction<'_, Sqlite>,
    asset_id: &str,
    profile_id: &str,
    enabled: bool,
    fallback_strategy: DeploymentStrategy,
) -> StoreResult<AssetMount> {
    let now = Utc::now().to_rfc3339();
    let existing = load_asset_mount_tx(tx, asset_id, profile_id).await?;
    let created_at = existing
        .as_ref()
        .map(|mount| mount.created_at.clone())
        .unwrap_or_else(|| now.clone());

    sqlx::query(sql::UPSERT_ASSET_MOUNT)
        .bind(asset_id)
        .bind(profile_id)
        .bind(if enabled { 1_i64 } else { 0_i64 })
        .bind(&created_at)
        .bind(&now)
        .execute(&mut **tx)
        .await?;

    if let Some(mount) = load_asset_mount_tx(tx, asset_id, profile_id).await? {
        return Ok(mount);
    }

    Ok(AssetMount {
        asset_id: asset_id.to_string(),
        profile_id: profile_id.to_string(),
        enabled,
        strategy: fallback_strategy,
        created_at,
        updated_at: now,
    })
}

fn decode_target_strategy(value: &str) -> StoreResult<DeploymentStrategy> {
    match value {
        "manifest_reference" => Ok(DeploymentStrategy::ManifestReference),
        "config_merge" => Ok(DeploymentStrategy::ConfigMerge),
        "symlink_to_source" | "symlink" => Ok(DeploymentStrategy::SymlinkToSource),
        "copy_to_target" | "copy" => Ok(DeploymentStrategy::CopyToTarget),
        "render" => Ok(DeploymentStrategy::Render),
        "append" => Ok(DeploymentStrategy::Append),
        other => Err(StoreError::Validation(format!(
            "unsupported skill_mount_targets.strategy: {other}"
        ))),
    }
}

fn map_sqlx_mount(row: &SqliteRow) -> StoreResult<AssetMount> {
    Ok(AssetMount {
        asset_id: row.try_get(0)?,
        profile_id: row.try_get(1)?,
        enabled: row.try_get::<i64, _>(2)? == 1,
        strategy: decode_target_strategy(&row.try_get::<String, _>(3)?)?,
        created_at: row.try_get(4)?,
        updated_at: row.try_get(5)?,
    })
}

#[cfg(test)]
#[path = "mount_repo_tests.rs"]
mod tests;
