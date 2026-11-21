use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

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

impl UsageDailyRow {
    /// Builds a zeroed bucket; `project_path` must be `''` for unattributed usage.
    pub fn new(
        tenant_id: impl Into<String>,
        usage_date: impl Into<String>,
        source_id: impl Into<String>,
        project_path: impl Into<String>,
        provider: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            usage_date: usage_date.into(),
            source_id: source_id.into(),
            project_path: project_path.into(),
            provider: provider.into(),
            model: model.into(),
            requests_count: 0,
            input_tokens: 0,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            output_tokens: 0,
            host_reported_cost: None,
            host_reported_currency: None,
            adapter_id: String::new(),
            updated_at: String::new(),
        }
    }
}

fn row_to_usage_daily(row: &sqlx::sqlite::SqliteRow) -> UsageDailyRow {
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

/// Atomically replaces every daily bucket for one source on or after `min_date`
/// (single transaction: delete-then-insert). Buckets older than `min_date` are kept.
pub async fn replace_usage_daily_for_source_since_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    source_id: &str,
    min_date: &str,
    rows: &[UsageDailyRow],
) -> StoreResult<u64> {
    if source_id.trim().is_empty() {
        return Err(StoreError::Validation(
            "source_id cannot be empty".to_string(),
        ));
    }
    if min_date.trim().is_empty() {
        return Err(StoreError::Validation(
            "min_date cannot be empty".to_string(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin().await?;

    sqlx::query(
        "DELETE FROM conversation_usage_daily WHERE tenant_id = ? AND source_id = ? AND usage_date >= ?",
    )
    .bind(tenant_id)
    .bind(source_id)
    .bind(min_date)
    .execute(&mut *tx)
    .await?;

    let mut written = 0u64;
    for row in rows {
        let updated_at = if row.updated_at.trim().is_empty() {
            now.as_str()
        } else {
            row.updated_at.as_str()
        };
        sqlx::query(
            r#"
            INSERT INTO conversation_usage_daily (
                tenant_id, usage_date, source_id, project_path, provider, model,
                requests_count, input_tokens, cache_read_tokens, cache_write_tokens,
                reasoning_tokens, output_tokens, host_reported_cost,
                host_reported_currency, adapter_id, updated_at
            ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(tenant_id, usage_date, source_id, project_path, provider, model)
            DO UPDATE SET
                requests_count = excluded.requests_count,
                input_tokens = excluded.input_tokens,
                cache_read_tokens = excluded.cache_read_tokens,
                cache_write_tokens = excluded.cache_write_tokens,
                reasoning_tokens = excluded.reasoning_tokens,
                output_tokens = excluded.output_tokens,
                host_reported_cost = excluded.host_reported_cost,
                host_reported_currency = excluded.host_reported_currency,
                adapter_id = excluded.adapter_id,
                updated_at = excluded.updated_at
            "#,
        )
        .bind(&row.tenant_id)
        .bind(&row.usage_date)
        .bind(&row.source_id)
        .bind(&row.project_path)
        .bind(&row.provider)
        .bind(&row.model)
        .bind(row.requests_count)
        .bind(row.input_tokens)
        .bind(row.cache_read_tokens)
        .bind(row.cache_write_tokens)
        .bind(row.reasoning_tokens)
        .bind(row.output_tokens)
        .bind(row.host_reported_cost)
        .bind(&row.host_reported_currency)
        .bind(&row.adapter_id)
        .bind(updated_at)
        .execute(&mut *tx)
        .await?;
        written += 1;
    }

    tx.commit().await?;
    Ok(written)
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

#[cfg(test)]
#[path = "usage_daily_repo_tests.rs"]
mod tests;
