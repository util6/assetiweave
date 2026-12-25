use asset_core::db::StoreResult;
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

/// Reads a pricing KV value (exchange rate, active channel, catalog version, …).
pub async fn get_pricing_metadata_sqlx(
    pool: &SqlitePool,
    key: &str,
) -> StoreResult<Option<String>> {
    let row = sqlx::query("SELECT value FROM model_pricing_metadata WHERE key = ?")
        .bind(key)
        .fetch_optional(pool)
        .await?;

    Ok(row.map(|r| r.get("value")))
}

pub async fn set_pricing_metadata_sqlx(
    pool: &SqlitePool,
    key: &str,
    value: &str,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO model_pricing_metadata (key, value, updated_at)
        VALUES (?, ?, ?)
        ON CONFLICT(key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(key)
    .bind(value)
    .bind(&now)
    .execute(pool)
    .await?;

    Ok(())
}

/// Upserts a pricing metadata entry and bumps `StateDomain::Settings` in the same transaction.
pub async fn set_pricing_metadata_with_revision_sqlx(
    pool: &SqlitePool,
    key: &str,
    value: &str,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    sqlx::query(
        r#"
        INSERT INTO model_pricing_metadata (key, value, updated_at)
        VALUES (?, ?, ?)
        ON CONFLICT(key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(key)
    .bind(value)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    asset_core::db::bump_state_revision_sqlx(&mut tx, asset_core::contracts::StateDomain::Settings)
        .await
        .map_err(asset_core::db::StoreError::external)?;
    if key == "usd_to_cny_rate" {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Conversations,
        )
        .await
        .map_err(asset_core::db::StoreError::external)?;
    }
    tx.commit()
        .await
        .map_err(asset_core::db::StoreError::external)
}

/// Deletes a pricing metadata entry and bumps `StateDomain::Settings` in the same transaction.
pub async fn delete_pricing_metadata_with_revision_sqlx(
    pool: &SqlitePool,
    key: &str,
) -> StoreResult<()> {
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    sqlx::query("DELETE FROM model_pricing_metadata WHERE key = ?")
        .bind(key)
        .execute(&mut *tx)
        .await?;
    asset_core::db::bump_state_revision_sqlx(&mut tx, asset_core::contracts::StateDomain::Settings)
        .await
        .map_err(asset_core::db::StoreError::external)?;
    if key == "usd_to_cny_rate" {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Conversations,
        )
        .await
        .map_err(asset_core::db::StoreError::external)?;
    }
    tx.commit()
        .await
        .map_err(asset_core::db::StoreError::external)
}

/// Reads the active USD→CNY rate, falling back to the bundled default.
pub async fn load_usd_to_cny_rate_sqlx(pool: &SqlitePool) -> StoreResult<f64> {
    let raw = get_pricing_metadata_sqlx(pool, "usd_to_cny_rate").await?;
    Ok(raw
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(crate::pricing::pricing::DEFAULT_USD_TO_CNY_RATE))
}
