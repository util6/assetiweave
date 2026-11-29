use crate::backend::domain::conversations::local_pricing::{
    LocalBindingAction, LocalBindingRule, LocalPricingResolver, LocalPricingRow,
};
use crate::backend::domain::conversations::model_tags::{encode_tag_ids_json, parse_tag_ids_json};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

/// Migration text kept in Rust so tests (and future repair flows) can re-execute the
/// lossless backfill against a live pool.
#[cfg(test)]
pub(crate) const LOCAL_PRICING_MIGRATION_SQL: &str =
    include_str!("../../../migrations/20261122000001_local_pricing_and_usage_daily.sql");

/// Drop script for the three legacy pricing / usage tables, shared with the #238
/// legacy-upgrade rehearsal so the test proves the exact production SQL is idempotent.
#[cfg(test)]
pub(crate) const DROP_LEGACY_PRICING_USAGE_TABLES_SQL: &str =
    include_str!("../../../migrations/20261122000002_drop_legacy_pricing_and_usage_tables.sql");

const PRICING_COLUMNS: &str = r#"
    tenant_id, base_model_id, provider,
    ref_source_channel, ref_raw_currency, ref_raw_input_per_million,
    ref_raw_cache_read_per_million, ref_raw_cache_write_per_million,
    ref_raw_reasoning_per_million, ref_raw_output_per_million, ref_synced_at,
    price_locked, override_currency, override_input_per_million,
    override_cache_read_per_million, override_cache_write_per_million,
    override_reasoning_per_million, override_output_per_million,
    tag_ids_json, created_at, updated_at
"#;

/// One converged local pricing row: a remote/bundled reference snapshot plus an
/// optional user-locked override. The two price groups never overwrite each other.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalModelPricing {
    pub tenant_id: String,
    pub base_model_id: String,
    pub provider: String,
    pub ref_source_channel: Option<String>,
    pub ref_raw_currency: Option<String>,
    pub ref_raw_input_per_million: Option<f64>,
    pub ref_raw_cache_read_per_million: Option<f64>,
    pub ref_raw_cache_write_per_million: Option<f64>,
    pub ref_raw_reasoning_per_million: Option<f64>,
    pub ref_raw_output_per_million: Option<f64>,
    pub ref_synced_at: Option<String>,
    pub price_locked: bool,
    pub override_currency: Option<String>,
    pub override_input_per_million: Option<f64>,
    pub override_cache_read_per_million: Option<f64>,
    pub override_cache_write_per_million: Option<f64>,
    pub override_reasoning_per_million: Option<f64>,
    pub override_output_per_million: Option<f64>,
    pub tag_ids: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Remote reference snapshot written by catalog sync. Only `ref_*` columns are
/// written; override prices and the lock flag are left untouched.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LocalReferencePrice {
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

/// Manual CNY price written together with `price_locked = 1`. Only `override_*`
/// columns are written; the reference snapshot is left untouched.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalOverridePrice {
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

fn row_to_pricing(row: &sqlx::sqlite::SqliteRow) -> LocalModelPricing {
    LocalModelPricing {
        tenant_id: row.get("tenant_id"),
        base_model_id: row.get("base_model_id"),
        provider: row.get("provider"),
        ref_source_channel: row.get("ref_source_channel"),
        ref_raw_currency: row.get("ref_raw_currency"),
        ref_raw_input_per_million: row.get("ref_raw_input_per_million"),
        ref_raw_cache_read_per_million: row.get("ref_raw_cache_read_per_million"),
        ref_raw_cache_write_per_million: row.get("ref_raw_cache_write_per_million"),
        ref_raw_reasoning_per_million: row.get("ref_raw_reasoning_per_million"),
        ref_raw_output_per_million: row.get("ref_raw_output_per_million"),
        ref_synced_at: row.get("ref_synced_at"),
        price_locked: row.get::<i64, _>("price_locked") != 0,
        override_currency: row.get("override_currency"),
        override_input_per_million: row.get("override_input_per_million"),
        override_cache_read_per_million: row.get("override_cache_read_per_million"),
        override_cache_write_per_million: row.get("override_cache_write_per_million"),
        override_reasoning_per_million: row.get("override_reasoning_per_million"),
        override_output_per_million: row.get("override_output_per_million"),
        tag_ids: parse_tag_ids_json(row.get::<Option<String>, _>("tag_ids_json").as_deref()),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

pub async fn load_local_model_pricing_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<LocalModelPricing>> {
    let sql = format!(
        "SELECT {PRICING_COLUMNS} FROM local_model_pricing WHERE tenant_id = ? ORDER BY base_model_id"
    );
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(tenant_id)
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(row_to_pricing).collect())
}

pub async fn get_local_model_pricing_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    base_model_id: &str,
) -> StoreResult<Option<LocalModelPricing>> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let sql = format!(
        "SELECT {PRICING_COLUMNS} FROM local_model_pricing WHERE tenant_id = ? AND base_model_id = ? LIMIT 1"
    );
    let row = sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(tenant_id)
        .bind(base_model_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(row_to_pricing))
}

pub async fn upsert_local_ref_price_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    base_model_id: &str,
    price: &LocalReferencePrice,
) -> StoreResult<()> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            tenant_id, base_model_id, provider,
            ref_source_channel, ref_raw_currency, ref_raw_input_per_million,
            ref_raw_cache_read_per_million, ref_raw_cache_write_per_million,
            ref_raw_reasoning_per_million, ref_raw_output_per_million, ref_synced_at,
            created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(tenant_id, base_model_id) DO UPDATE SET
            provider = CASE WHEN excluded.provider <> '' THEN excluded.provider
                            ELSE local_model_pricing.provider END,
            ref_source_channel = excluded.ref_source_channel,
            ref_raw_currency = excluded.ref_raw_currency,
            ref_raw_input_per_million = excluded.ref_raw_input_per_million,
            ref_raw_cache_read_per_million = excluded.ref_raw_cache_read_per_million,
            ref_raw_cache_write_per_million = excluded.ref_raw_cache_write_per_million,
            ref_raw_reasoning_per_million = excluded.ref_raw_reasoning_per_million,
            ref_raw_output_per_million = excluded.ref_raw_output_per_million,
            ref_synced_at = excluded.ref_synced_at,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(base_model_id)
    .bind(price.provider.trim())
    .bind(&price.source_channel)
    .bind(&price.raw_currency)
    .bind(price.input_per_million)
    .bind(price.cache_read_per_million)
    .bind(price.cache_write_per_million)
    .bind(price.reasoning_per_million)
    .bind(price.output_per_million)
    .bind(&price.synced_at)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn upsert_local_override_price_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    base_model_id: &str,
    price: &LocalOverridePrice,
) -> StoreResult<()> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            tenant_id, base_model_id, provider,
            price_locked, override_currency, override_input_per_million,
            override_cache_read_per_million, override_cache_write_per_million,
            override_reasoning_per_million, override_output_per_million,
            created_at, updated_at
        ) VALUES (?, ?, '', 1, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(tenant_id, base_model_id) DO UPDATE SET
            price_locked = 1,
            override_currency = excluded.override_currency,
            override_input_per_million = excluded.override_input_per_million,
            override_cache_read_per_million = excluded.override_cache_read_per_million,
            override_cache_write_per_million = excluded.override_cache_write_per_million,
            override_reasoning_per_million = excluded.override_reasoning_per_million,
            override_output_per_million = excluded.override_output_per_million,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(base_model_id)
    .bind(price.currency.trim())
    .bind(price.input_per_million)
    .bind(price.cache_read_per_million)
    .bind(price.cache_write_per_million)
    .bind(price.reasoning_per_million)
    .bind(price.output_per_million)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Toggles `price_locked` only. Unlocking keeps the previously stored `ref_*`
/// snapshot so the dashboard falls back to the reference price immediately.
pub async fn set_local_model_price_locked_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    base_model_id: &str,
    locked: bool,
) -> StoreResult<bool> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    let result = sqlx::query(
        r#"
        UPDATE local_model_pricing
        SET price_locked = ?, updated_at = ?
        WHERE tenant_id = ? AND base_model_id = ?
        "#,
    )
    .bind(if locked { 1i64 } else { 0i64 })
    .bind(&now)
    .bind(tenant_id)
    .bind(base_model_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() > 0)
}

/// Deletes one local pricing row and reports whether a row was removed.
///
/// The id is only trimmed, never canonicalised: callers that merge duplicate rows
/// must decide the canonical target themselves and delete the exact old key.
pub async fn delete_local_model_pricing_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    base_model_id: &str,
) -> StoreResult<bool> {
    let trimmed = base_model_id.trim();
    if trimmed.is_empty() {
        return Ok(false);
    }
    let result =
        sqlx::query("DELETE FROM local_model_pricing WHERE tenant_id = ? AND base_model_id = ?")
            .bind(tenant_id)
            .bind(trimmed)
            .execute(pool)
            .await?;
    Ok(result.rows_affected() > 0)
}

/// Updates only `tag_ids_json` on a canonical `base_model_id` row.
///
/// Clearing tags (`tag_ids.is_empty()`) updates existing rows to `NULL` without
/// inserting an empty unpriced row when absent. Non-empty tags insert with
/// `price_locked = 0` and NULL price columns so pricing fallbacks stay untouched.
pub async fn upsert_local_model_tag_ids_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    base_model_id: &str,
    tag_ids: &[String],
) -> StoreResult<()> {
    let base_model_id = validate_base_model_id(base_model_id)?;
    let now = Utc::now().to_rfc3339();
    let Some(tag_ids_json) = encode_tag_ids_json(tag_ids) else {
        sqlx::query(
            "UPDATE local_model_pricing SET tag_ids_json = NULL, updated_at = ? \
             WHERE tenant_id = ? AND base_model_id = ?",
        )
        .bind(&now)
        .bind(tenant_id)
        .bind(base_model_id)
        .execute(pool)
        .await?;
        return Ok(());
    };

    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            tenant_id, base_model_id, provider, tag_ids_json, created_at, updated_at
        ) VALUES (?, ?, '', ?, ?, ?)
        ON CONFLICT(tenant_id, base_model_id) DO UPDATE SET
            tag_ids_json = excluded.tag_ids_json,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(base_model_id)
    .bind(&tag_ids_json)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

impl From<LocalModelPricing> for LocalPricingRow {
    fn from(row: LocalModelPricing) -> Self {
        Self {
            base_model_id: row.base_model_id,
            provider: row.provider,
            ref_source_channel: row.ref_source_channel,
            ref_raw_currency: row.ref_raw_currency,
            ref_raw_input_per_million: row.ref_raw_input_per_million,
            ref_raw_cache_read_per_million: row.ref_raw_cache_read_per_million,
            ref_raw_cache_write_per_million: row.ref_raw_cache_write_per_million,
            ref_raw_reasoning_per_million: row.ref_raw_reasoning_per_million,
            ref_raw_output_per_million: row.ref_raw_output_per_million,
            ref_synced_at: row.ref_synced_at,
            price_locked: row.price_locked,
            override_input_per_million: row.override_input_per_million,
            override_cache_read_per_million: row.override_cache_read_per_million,
            override_cache_write_per_million: row.override_cache_write_per_million,
            override_reasoning_per_million: row.override_reasoning_per_million,
            override_output_per_million: row.override_output_per_million,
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
                // A rebind without a usable target cannot be honoured; degrade to an
                // unmerged auto rule instead of silently falling back to the catalog.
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
    tenant_id: &str,
    rate: f64,
) -> StoreResult<LocalPricingResolver> {
    let rows: Vec<LocalPricingRow> = load_local_model_pricing_sqlx(pool, tenant_id)
        .await?
        .into_iter()
        .map(LocalPricingRow::from)
        .collect();
    let bindings = super::local_model_binding_repo::load_local_model_bindings_sqlx(pool, tenant_id)
        .await?
        .into_iter()
        .filter_map(binding_to_rule)
        .collect();
    Ok(LocalPricingResolver::new(rate, rows, bindings))
}

#[cfg(test)]
#[path = "local_pricing_repo_tests.rs"]
mod tests;
