use crate::backend::store::StoreResult;
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

/// Reads a pricing KV value (exchange rate, active channel, catalog version, …).
pub async fn get_pricing_metadata_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    key: &str,
) -> StoreResult<Option<String>> {
    let row =
        sqlx::query("SELECT value FROM model_pricing_metadata WHERE tenant_id = ? AND key = ?")
            .bind(tenant_id)
            .bind(key)
            .fetch_optional(pool)
            .await?;

    Ok(row.map(|r| r.get("value")))
}

pub async fn set_pricing_metadata_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    key: &str,
    value: &str,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO model_pricing_metadata (tenant_id, key, value, updated_at)
        VALUES (?, ?, ?, ?)
        ON CONFLICT(tenant_id, key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(key)
    .bind(value)
    .bind(&now)
    .execute(pool)
    .await?;

    Ok(())
}

/// Reads the tenant's active USD→CNY rate, falling back to the bundled default.
pub async fn load_usd_to_cny_rate_sqlx(pool: &SqlitePool, tenant_id: &str) -> StoreResult<f64> {
    let raw = get_pricing_metadata_sqlx(pool, tenant_id, "usd_to_cny_rate").await?;
    Ok(raw
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(crate::backend::domain::conversations::pricing::DEFAULT_USD_TO_CNY_RATE))
}
