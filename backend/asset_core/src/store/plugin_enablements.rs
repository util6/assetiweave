use crate::backend::domain::StateDomain;
use crate::backend::store::{
    begin_immediate, bump_state_revision_all_tenants_sqlx, StoreError, StoreResult,
};
use chrono::Utc;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::BTreeSet;

const SELECT_ENABLED_PLUGINS: &str = "SELECT plugin_id FROM plugin_enablements WHERE enabled = 1";
const HAS_ANY_PLUGIN_ENABLEMENTS: &str = "SELECT 1 FROM plugin_enablements LIMIT 1";
const DELETE_PLUGIN_ENABLEMENT: &str = "DELETE FROM plugin_enablements WHERE plugin_id = ?1";
const UPSERT_PLUGIN_ENABLEMENT: &str = r#"
INSERT INTO plugin_enablements (plugin_id, enabled, updated_at)
VALUES (?1, ?2, ?3)
ON CONFLICT(plugin_id) DO UPDATE SET
    enabled = excluded.enabled,
    updated_at = excluded.updated_at
"#;

/// Return every plugin id currently declared enabled in `plugin_enablements`.
pub async fn list_enabled_plugin_ids_sqlx(pool: &SqlitePool) -> StoreResult<BTreeSet<String>> {
    let rows = sqlx::query_scalar::<_, String>(SELECT_ENABLED_PLUGINS)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(rows.into_iter().collect())
}

/// Whether `plugin_enablements` already holds at least one declaration row.
pub async fn has_any_plugin_enablements_sqlx(pool: &SqlitePool) -> StoreResult<bool> {
    let row = sqlx::query_scalar::<_, i64>(HAS_ANY_PLUGIN_ENABLEMENTS)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?;
    Ok(row.is_some())
}

/// Remove one plugin id row from `plugin_enablements` inside the caller's transaction.
pub async fn delete_plugin_enablement_sqlx_tx(
    connection: &mut SqliteConnection,
    plugin_id: &str,
) -> StoreResult<()> {
    sqlx::query(DELETE_PLUGIN_ENABLEMENT)
        .bind(plugin_id)
        .execute(&mut *connection)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// Record one plugin's enable/disable declaration inside the caller's transaction.
pub async fn set_plugin_enabled_sqlx_tx(
    connection: &mut SqliteConnection,
    plugin_id: &str,
    enabled: bool,
) -> StoreResult<()> {
    let updated_at = Utc::now().to_rfc3339();
    sqlx::query(UPSERT_PLUGIN_ENABLEMENT)
        .bind(plugin_id)
        .bind(if enabled { 1_i64 } else { 0_i64 })
        .bind(updated_at)
        .execute(&mut *connection)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// Atomically persist one plugin's enablement declaration, clear any stale
/// alias rows (`alias != plugin_id`), and advance the `adapters` revision
/// across every tenant so any resident window refreshes.
pub async fn set_plugin_enabled_clearing_aliases_and_bump_adapters_sqlx(
    pool: &SqlitePool,
    plugin_id: &str,
    clear_aliases: &[&str],
    enabled: bool,
) -> StoreResult<()> {
    let mut tx = begin_immediate(pool).await?;
    for alias in clear_aliases {
        if *alias != plugin_id {
            delete_plugin_enablement_sqlx_tx(&mut tx, alias).await?;
        }
    }
    set_plugin_enabled_sqlx_tx(&mut tx, plugin_id, enabled).await?;
    bump_state_revision_all_tenants_sqlx(&mut tx, StateDomain::Adapters).await?;
    tx.commit().await.map_err(StoreError::external)
}

/// Atomically persist one plugin's enablement declaration and advance the
/// `adapters` revision across every tenant so any resident window refreshes.
pub async fn set_plugin_enabled_and_bump_adapters_sqlx(
    pool: &SqlitePool,
    plugin_id: &str,
    enabled: bool,
) -> StoreResult<()> {
    set_plugin_enabled_clearing_aliases_and_bump_adapters_sqlx(pool, plugin_id, &[], enabled).await
}

#[cfg(test)]
#[path = "plugin_enablements_tests.rs"]
mod tests;
