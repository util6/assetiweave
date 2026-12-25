use crate::pricing::local_pricing::{
    LocalBindingAction, LocalBindingRule, LocalPricingResolver, LocalPricingRow,
};
use crate::pricing::model_tags::{encode_tag_ids_json, parse_tag_ids_json};
use crate::pricing::pricing::round_money;
use asset_core::contracts::StateDomain;
use asset_core::db::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqliteConnection, SqlitePool};

/// Migration text kept in Rust so tests (and future repair flows) can re-execute the
/// lossless backfill against a live pool.
#[cfg(test)]
pub(crate) const LOCAL_PRICING_MIGRATION_SQL: &str =
    include_str!("../../../asset_core/migrations/20261122000001_local_pricing_and_usage_daily.sql");

/// Drop script for the three legacy pricing / usage tables, shared with the #238
/// legacy-upgrade rehearsal so the test proves the exact production SQL is idempotent.
#[cfg(test)]
pub(crate) const DROP_LEGACY_PRICING_USAGE_TABLES_SQL: &str = include_str!(
    "../../../asset_core/migrations/20261122000002_drop_legacy_pricing_and_usage_tables.sql"
);

/// Dual-track pricing & timestamp normalization migration (#531), shared with repo tests.
#[cfg(test)]
pub(crate) const DUAL_TRACK_MIGRATION_SQL: &str = include_str!(
    "../../../asset_core/migrations/20261225000001_dual_track_pricing_and_timestamp_fix.sql"
);

const PRICING_COLUMNS: &str = r#"
    base_model_id, provider,
    api_source_channel, api_raw_currency, api_raw_input_per_million,
    api_raw_cache_read_per_million, api_raw_cache_write_per_million,
    api_raw_reasoning_per_million, api_raw_output_per_million, api_synced_at,
    custom_currency, custom_input_per_million,
    custom_cache_read_per_million, custom_cache_write_per_million,
    custom_reasoning_per_million, custom_output_per_million,
    tag_ids_json, created_at, updated_at
"#;

/// One converged local pricing row with symmetric, independent API (`api_*`) and
/// user custom (`custom_*`) price groups. The two tracks never overwrite each other.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalModelPricing {
    pub base_model_id: String,
    pub provider: String,
    pub api_source_channel: Option<String>,
    pub api_raw_currency: Option<String>,
    pub api_raw_input_per_million: Option<f64>,
    pub api_raw_cache_read_per_million: Option<f64>,
    pub api_raw_cache_write_per_million: Option<f64>,
    pub api_raw_reasoning_per_million: Option<f64>,
    pub api_raw_output_per_million: Option<f64>,
    pub api_synced_at: Option<String>,
    pub custom_currency: Option<String>,
    pub custom_input_per_million: Option<f64>,
    pub custom_cache_read_per_million: Option<f64>,
    pub custom_cache_write_per_million: Option<f64>,
    pub custom_reasoning_per_million: Option<f64>,
    pub custom_output_per_million: Option<f64>,
    pub tag_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl LocalModelPricing {
    /// True when any of the five custom rate columns is non-NULL (all-zero is a legal free price).
    pub fn has_custom_price(&self) -> bool {
        self.custom_input_per_million.is_some()
            || self.custom_cache_read_per_million.is_some()
            || self.custom_cache_write_per_million.is_some()
            || self.custom_reasoning_per_million.is_some()
            || self.custom_output_per_million.is_some()
    }

    /// True when the row carries a usable API reference price snapshot.
    pub fn has_api_price(&self) -> bool {
        self.api_raw_input_per_million.unwrap_or(0.0) > 0.0
            || self.api_raw_output_per_million.unwrap_or(0.0) > 0.0
    }
}

/// API reference snapshot written by catalog sync or lazy lookup.
/// Only `api_*` columns are written; `custom_*` columns are never touched.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LocalApiPrice {
    pub provider: String,
    pub source_channel: Option<String>,
    pub raw_currency: Option<String>,
    pub input_per_million: Option<f64>,
    pub cache_read_per_million: Option<f64>,
    pub cache_write_per_million: Option<f64>,
    pub reasoning_per_million: Option<f64>,
    pub output_per_million: Option<f64>,
    pub synced_at: Option<String>,
}

/// User custom price written in its original currency (`USD` or `CNY`).
/// Only `custom_*` columns are written; `api_*` columns are never touched.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalCustomPrice {
    pub currency: String,
    pub input_per_million: f64,
    pub cache_read_per_million: f64,
    pub cache_write_per_million: f64,
    pub reasoning_per_million: f64,
    pub output_per_million: f64,
}

fn validate_base_model_id(base_model_id: &str) -> StoreResult<&str> {
    let trimmed = base_model_id.trim();
    if trimmed.is_empty() {
        return Err(StoreError::Validation(
            "base_model_id cannot be empty".to_string(),
        ));
    }
    Ok(trimmed)
}

/// Validates and normalizes custom currency (`USD` / `CNY`) and all five non-negative finite rates.
pub fn validate_custom_price(price: &LocalCustomPrice) -> StoreResult<String> {
    let normalized_currency = price.currency.trim().to_ascii_uppercase();
    let currency = match normalized_currency.as_str() {
        "USD" | "CNY" => normalized_currency,
        _ => {
            return Err(StoreError::Validation(format!(
                "自定义价格币种仅支持 USD 或 CNY，收到: {}",
                price.currency.trim()
            )));
        }
    };
    for (label, value) in [
        ("input_per_million", price.input_per_million),
        ("cache_read_per_million", price.cache_read_per_million),
        ("cache_write_per_million", price.cache_write_per_million),
        ("reasoning_per_million", price.reasoning_per_million),
        ("output_per_million", price.output_per_million),
    ] {
        if !value.is_finite() || value < 0.0 {
            return Err(StoreError::Validation(format!(
                "{label} 必须为大于等于 0 的有限数值"
            )));
        }
    }
    Ok(currency)
}

fn row_to_pricing(row: &sqlx::sqlite::SqliteRow) -> LocalModelPricing {
    LocalModelPricing {
        base_model_id: row.get("base_model_id"),
        provider: row.get("provider"),
        api_source_channel: row.get("api_source_channel"),
        api_raw_currency: row.get("api_raw_currency"),
        api_raw_input_per_million: row.get("api_raw_input_per_million"),
        api_raw_cache_read_per_million: row.get("api_raw_cache_read_per_million"),
        api_raw_cache_write_per_million: row.get("api_raw_cache_write_per_million"),
        api_raw_reasoning_per_million: row.get("api_raw_reasoning_per_million"),
        api_raw_output_per_million: row.get("api_raw_output_per_million"),
        api_synced_at: row.get("api_synced_at"),
        custom_currency: row.get("custom_currency"),
        custom_input_per_million: row.get("custom_input_per_million"),
        custom_cache_read_per_million: row.get("custom_cache_read_per_million"),
        custom_cache_write_per_million: row.get("custom_cache_write_per_million"),
        custom_reasoning_per_million: row.get("custom_reasoning_per_million"),
        custom_output_per_million: row.get("custom_output_per_million"),
        tag_ids: parse_tag_ids_json(row.get::<Option<String>, _>("tag_ids_json").as_deref()),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

pub async fn load_local_model_pricing_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<LocalModelPricing>> {
    let sql = format!("SELECT {PRICING_COLUMNS} FROM local_model_pricing ORDER BY base_model_id");
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(row_to_pricing).collect())
}

pub async fn get_local_model_pricing_sqlx(
    pool: &SqlitePool,
    base_model_id: &str,
) -> StoreResult<Option<LocalModelPricing>> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let sql = format!(
        "SELECT {PRICING_COLUMNS} FROM local_model_pricing WHERE base_model_id = ? LIMIT 1"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(base_model_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(row_to_pricing))
}

pub async fn upsert_local_api_price_tx(
    conn: &mut SqliteConnection,
    base_model_id: &str,
    price: &LocalApiPrice,
) -> StoreResult<()> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            base_model_id, provider,
            api_source_channel, api_raw_currency, api_raw_input_per_million,
            api_raw_cache_read_per_million, api_raw_cache_write_per_million,
            api_raw_reasoning_per_million, api_raw_output_per_million, api_synced_at,
            created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(base_model_id) DO UPDATE SET
            provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                            ELSE local_model_pricing.provider END,
            api_source_channel = excluded.api_source_channel,
            api_raw_currency = excluded.api_raw_currency,
            api_raw_input_per_million = excluded.api_raw_input_per_million,
            api_raw_cache_read_per_million = excluded.api_raw_cache_read_per_million,
            api_raw_cache_write_per_million = excluded.api_raw_cache_write_per_million,
            api_raw_reasoning_per_million = excluded.api_raw_reasoning_per_million,
            api_raw_output_per_million = excluded.api_raw_output_per_million,
            api_synced_at = excluded.api_synced_at,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(base_model_id)
    .bind(price.provider.trim())
    .bind(&price.source_channel)
    .bind(&price.raw_currency)
    .bind(price.input_per_million.map(round_money))
    .bind(price.cache_read_per_million.map(round_money))
    .bind(price.cache_write_per_million.map(round_money))
    .bind(price.reasoning_per_million.map(round_money))
    .bind(price.output_per_million.map(round_money))
    .bind(&price.synced_at)
    .bind(&now)
    .bind(&now)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn upsert_local_api_price_sqlx(
    pool: &SqlitePool,
    base_model_id: &str,
    price: &LocalApiPrice,
) -> StoreResult<()> {
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    upsert_local_api_price_tx(&mut tx, base_model_id, price).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn upsert_local_custom_price_tx(
    conn: &mut SqliteConnection,
    base_model_id: &str,
    price: &LocalCustomPrice,
) -> StoreResult<()> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let currency = validate_custom_price(price)?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            base_model_id, provider,
            custom_currency, custom_input_per_million,
            custom_cache_read_per_million, custom_cache_write_per_million,
            custom_reasoning_per_million, custom_output_per_million,
            created_at, updated_at
        ) VALUES (?, '', ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(base_model_id) DO UPDATE SET
            custom_currency = excluded.custom_currency,
            custom_input_per_million = excluded.custom_input_per_million,
            custom_cache_read_per_million = excluded.custom_cache_read_per_million,
            custom_cache_write_per_million = excluded.custom_cache_write_per_million,
            custom_reasoning_per_million = excluded.custom_reasoning_per_million,
            custom_output_per_million = excluded.custom_output_per_million,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(base_model_id)
    .bind(&currency)
    .bind(round_money(price.input_per_million))
    .bind(round_money(price.cache_read_per_million))
    .bind(round_money(price.cache_write_per_million))
    .bind(round_money(price.reasoning_per_million))
    .bind(round_money(price.output_per_million))
    .bind(&now)
    .bind(&now)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn upsert_local_custom_price_sqlx(
    pool: &SqlitePool,
    base_model_id: &str,
    price: &LocalCustomPrice,
) -> StoreResult<()> {
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    upsert_local_custom_price_tx(&mut tx, base_model_id, price).await?;
    asset_core::db::bump_state_revision_sqlx(&mut tx, StateDomain::Conversations)
        .await
        .map_err(StoreError::external)?;
    tx.commit().await?;
    Ok(())
}

/// Clears only `custom_*` columns for one canonical base model, leaving `api_*` and tags intact.
pub async fn clear_local_custom_price_sqlx(
    pool: &SqlitePool,
    base_model_id: &str,
) -> StoreResult<bool> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let result = sqlx::query(
        r#"
        UPDATE local_model_pricing
        SET custom_currency = NULL,
            custom_input_per_million = NULL,
            custom_cache_read_per_million = NULL,
            custom_cache_write_per_million = NULL,
            custom_reasoning_per_million = NULL,
            custom_output_per_million = NULL,
            updated_at = ?
        WHERE base_model_id = ?
          AND (
              custom_currency IS NOT NULL
              OR custom_input_per_million IS NOT NULL
              OR custom_cache_read_per_million IS NOT NULL
              OR custom_cache_write_per_million IS NOT NULL
              OR custom_reasoning_per_million IS NOT NULL
              OR custom_output_per_million IS NOT NULL
          )
        "#,
    )
    .bind(&now)
    .bind(base_model_id)
    .execute(&mut *tx)
    .await?;
    let changed = result.rows_affected() > 0;
    if changed {
        asset_core::db::bump_state_revision_sqlx(&mut tx, StateDomain::Conversations)
            .await
            .map_err(StoreError::external)?;
    }
    tx.commit().await?;
    Ok(changed)
}

/// Copies API original currency + five rates into `custom_*` only for rows that currently
/// have no custom price set (all five `custom_*_per_million` columns are NULL).
pub async fn fill_missing_custom_prices_sqlx(
    pool: &SqlitePool,
    entries: &[(String, String, LocalCustomPrice)],
) -> StoreResult<usize> {
    if entries.is_empty() {
        return Ok(0);
    }
    let mut validated = Vec::with_capacity(entries.len());
    for (base_model_id, provider, price) in entries {
        let base_model_id = validate_base_model_id(base_model_id)?.to_string();
        let currency = validate_custom_price(price)?;
        validated.push((
            base_model_id,
            provider.trim().to_string(),
            currency,
            price.clone(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let mut filled = 0usize;
    for (base_model_id, provider, currency, price) in validated {
        let result = sqlx::query(
            r#"
            INSERT INTO local_model_pricing (
                base_model_id, provider,
                custom_currency, custom_input_per_million,
                custom_cache_read_per_million, custom_cache_write_per_million,
                custom_reasoning_per_million, custom_output_per_million,
                created_at, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(base_model_id) DO UPDATE SET
                provider = CASE WHEN local_model_pricing.provider = '' AND excluded.provider <> ''
                                THEN excluded.provider
                                ELSE local_model_pricing.provider END,
                custom_currency = excluded.custom_currency,
                custom_input_per_million = excluded.custom_input_per_million,
                custom_cache_read_per_million = excluded.custom_cache_read_per_million,
                custom_cache_write_per_million = excluded.custom_cache_write_per_million,
                custom_reasoning_per_million = excluded.custom_reasoning_per_million,
                custom_output_per_million = excluded.custom_output_per_million,
                updated_at = excluded.updated_at
            WHERE local_model_pricing.custom_input_per_million IS NULL
              AND local_model_pricing.custom_cache_read_per_million IS NULL
              AND local_model_pricing.custom_cache_write_per_million IS NULL
              AND local_model_pricing.custom_reasoning_per_million IS NULL
              AND local_model_pricing.custom_output_per_million IS NULL
            "#,
        )
        .bind(&base_model_id)
        .bind(&provider)
        .bind(&currency)
        .bind(round_money(price.input_per_million))
        .bind(round_money(price.cache_read_per_million))
        .bind(round_money(price.cache_write_per_million))
        .bind(round_money(price.reasoning_per_million))
        .bind(round_money(price.output_per_million))
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        filled += result.rows_affected() as usize;
    }
    if filled > 0 {
        asset_core::db::bump_state_revision_sqlx(&mut tx, StateDomain::Conversations)
            .await
            .map_err(StoreError::external)?;
    }
    tx.commit().await?;
    Ok(filled)
}

/// Deletes one local pricing row and reports whether a row was removed.
///
/// The id is only trimmed, never canonicalised: callers that merge duplicate rows
/// must decide the canonical target themselves and delete the exact old key.
pub async fn delete_local_model_pricing_sqlx(
    pool: &SqlitePool,
    base_model_id: &str,
) -> StoreResult<bool> {
    let trimmed = base_model_id.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let result = sqlx::query("DELETE FROM local_model_pricing WHERE base_model_id = ?")
        .bind(trimmed)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}

/// Updates only `tag_ids_json` on a canonical `base_model_id` row inside an existing connection.
pub async fn upsert_local_model_tag_ids_tx(
    conn: &mut SqliteConnection,
    base_model_id: &str,
    tag_ids: &[String],
) -> StoreResult<()> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    let Some(tag_ids_json) = encode_tag_ids_json(tag_ids) else {
        sqlx::query(
            "UPDATE local_model_pricing SET tag_ids_json = NULL, updated_at = ? \
             WHERE base_model_id = ?",
        )
        .bind(&now)
        .bind(base_model_id)
        .execute(conn)
        .await?;
        return Ok(());
    };

    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            base_model_id, provider, tag_ids_json, created_at, updated_at
        ) VALUES (?, '', ?, ?, ?)
        ON CONFLICT(base_model_id) DO UPDATE SET
            tag_ids_json = excluded.tag_ids_json,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(base_model_id)
    .bind(&tag_ids_json)
    .bind(&now)
    .bind(&now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Updates only `tag_ids_json` on a canonical `base_model_id` row and bumps `StateDomain::Conversations`.
pub async fn upsert_local_model_tag_ids_sqlx(
    pool: &SqlitePool,
    base_model_id: &str,
    tag_ids: &[String],
) -> StoreResult<()> {
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    upsert_local_model_tag_ids_tx(&mut tx, base_model_id, tag_ids).await?;
    asset_core::db::bump_state_revision_sqlx(&mut tx, StateDomain::Conversations)
        .await
        .map_err(StoreError::external)?;
    tx.commit().await?;
    Ok(())
}

impl From<LocalModelPricing> for LocalPricingRow {
    fn from(row: LocalModelPricing) -> Self {
        Self {
            base_model_id: row.base_model_id,
            provider: row.provider,
            api_source_channel: row.api_source_channel,
            api_raw_currency: row.api_raw_currency,
            api_raw_input_per_million: row.api_raw_input_per_million,
            api_raw_cache_read_per_million: row.api_raw_cache_read_per_million,
            api_raw_cache_write_per_million: row.api_raw_cache_write_per_million,
            api_raw_reasoning_per_million: row.api_raw_reasoning_per_million,
            api_raw_output_per_million: row.api_raw_output_per_million,
            api_synced_at: row.api_synced_at,
            custom_currency: row.custom_currency,
            custom_input_per_million: row.custom_input_per_million,
            custom_cache_read_per_million: row.custom_cache_read_per_million,
            custom_cache_write_per_million: row.custom_cache_write_per_million,
            custom_reasoning_per_million: row.custom_reasoning_per_million,
            custom_output_per_million: row.custom_output_per_million,
            tag_ids: row.tag_ids,
        }
    }
}

/// Maps a store ledger row to a domain rule, preserving all three states.
///
/// `Auto(None)` must be kept (never filtered out): an explicit `auto` row with no
/// target means "this raw name is unmerged dirty text", which is different from
/// having no ledger row at all (where [`canonical_base_model`] may still merge it).
fn binding_to_rule(
    binding: super::local_model_binding_repo::LocalModelBinding,
) -> Option<LocalBindingRule> {
    use super::local_model_binding_repo::LocalBindingAction as StoreAction;
    let raw_model_norm = binding.raw_model_norm.trim().to_ascii_lowercase();
    if raw_model_norm.is_empty() {
        return None;
    }
    let action = match binding.action {
        StoreAction::Ignore => LocalBindingAction::Ignore,
        StoreAction::Rebind => {
            let target = binding.target_base_model_id.unwrap_or_default();
            let target = target.trim().to_string();
            if target.is_empty() {
                LocalBindingAction::Auto(None)
            } else {
                LocalBindingAction::Rebind(target)
            }
        }
        StoreAction::Auto => {
            let target = binding.target_base_model_id.unwrap_or_default();
            let target = target.trim().to_string();
            if target.is_empty() {
                LocalBindingAction::Auto(None)
            } else {
                LocalBindingAction::Auto(Some(target))
            }
        }
    };
    Some(LocalBindingRule {
        raw_model_norm,
        action,
    })
}

/// Builds the pure in-memory pricing resolver from the two local business tables.
pub async fn load_local_pricing_resolver_sqlx(
    pool: &SqlitePool,
    rate: f64,
) -> StoreResult<LocalPricingResolver> {
    let rows: Vec<LocalPricingRow> = load_local_model_pricing_sqlx(pool)
        .await?
        .into_iter()
        .map(LocalPricingRow::from)
        .collect();
    let bindings = super::local_model_binding_repo::load_local_model_bindings_sqlx(pool)
        .await?
        .into_iter()
        .filter_map(binding_to_rule)
        .collect();
    Ok(LocalPricingResolver::new(rate, rows, bindings))
}

#[cfg(test)]
#[path = "local_pricing_repo_tests.rs"]
mod tests;
