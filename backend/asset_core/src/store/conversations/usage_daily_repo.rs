//! Read-only access to the retired `conversation_usage_daily` aggregate.
//!
//! Turn usage is now collected per conversation turn (`conversation_turns.usage_json`)
//! and the dashboard reads it directly (`usage_query`). This module only keeps the
//! historical read path so the #233 migration tests can assert the backfilled table;
//! the table itself is dropped in the follow-up cleanup ticket.

use crate::backend::store::StoreResult;
use sqlx::SqlitePool;

/// One aggregated daily usage row (no cost estimates: only atomic token counters and
/// the host-reported amount, if the host reported one).
#[derive(Debug, Clone, PartialEq)]
pub struct UsageDailyRow {
    pub tenant_id: String,
    pub usage_date: String,
    pub source_id: String,
    pub project_path: String,
    pub provider: String,
    pub model: String,
    pub requests_count: i64,
    pub input_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub reasoning_tokens: i64,
    pub output_tokens: i64,
    pub host_reported_cost: Option<f64>,
    pub host_reported_currency: Option<String>,
    pub adapter_id: String,
    pub updated_at: String,
}

fn row_to_usage_daily(row: &sqlx::sqlite::SqliteRow) -> UsageDailyRow {
    use sqlx::Row as _;

    UsageDailyRow {
        tenant_id: row.get("tenant_id"),
        usage_date: row.get("usage_date"),
        source_id: row.get("source_id"),
        project_path: row.get("project_path"),
        provider: row.get("provider"),
        model: row.get("model"),
        requests_count: row.get("requests_count"),
        input_tokens: row.get("input_tokens"),
        cache_read_tokens: row.get("cache_read_tokens"),
        cache_write_tokens: row.get("cache_write_tokens"),
        reasoning_tokens: row.get("reasoning_tokens"),
        output_tokens: row.get("output_tokens"),
        host_reported_cost: row.get("host_reported_cost"),
        host_reported_currency: row.get("host_reported_currency"),
        adapter_id: row.get("adapter_id"),
        updated_at: row.get("updated_at"),
    }
}

/// Loads daily buckets in an inclusive `YYYY-MM-DD` date range, with optional
/// source / project / model filters.
pub async fn load_usage_daily_rows_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    from_date: &str,
    to_date: &str,
    source_id: Option<&str>,
    project_path: Option<&str>,
    model: Option<&str>,
) -> StoreResult<Vec<UsageDailyRow>> {
    let rows = sqlx::query(
        r#"
        SELECT tenant_id, usage_date, source_id, project_path, provider, model,
               requests_count, input_tokens, cache_read_tokens, cache_write_tokens,
               reasoning_tokens, output_tokens, host_reported_cost,
               host_reported_currency, adapter_id, updated_at
        FROM conversation_usage_daily
        WHERE tenant_id = ?
          AND usage_date >= ?
          AND usage_date <= ?
          AND (? IS NULL OR source_id = ?)
          AND (? IS NULL OR project_path = ?)
          AND (? IS NULL OR model = ?)
        ORDER BY usage_date, source_id, project_path, provider, model
        "#,
    )
    .bind(tenant_id)
    .bind(from_date)
    .bind(to_date)
    .bind(source_id)
    .bind(source_id)
    .bind(project_path)
    .bind(project_path)
    .bind(model)
    .bind(model)
    .fetch_all(pool)
    .await?;
    Ok(rows.iter().map(row_to_usage_daily).collect())
}
