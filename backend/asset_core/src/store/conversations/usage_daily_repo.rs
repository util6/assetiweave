use crate::backend::store::conversations::usage_repo::RawUsageEventInput;
use crate::backend::store::{StoreError, StoreResult};
use chrono::{DateTime, Duration, Utc};
use sqlx::{AssertSqlSafe, Row as _, SqlitePool};
use std::collections::{BTreeSet, HashMap};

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

/// Local-calendar `YYYY-MM-DD` key for one RFC3339 timestamp.
///
/// The scan aggregates host-log events by the local calendar day of the host that
/// produced them, so `tz_offset_minutes` is the machine's UTC offset at scan time.
pub fn usage_local_date(timestamp: &str, tz_offset_minutes: i32) -> Option<String> {
    let parsed = DateTime::parse_from_rfc3339(timestamp.trim()).ok()?;
    let local = parsed.with_timezone(&Utc) + Duration::minutes(tz_offset_minutes as i64);
    Some(local.date_naive().format("%Y-%m-%d").to_string())
}

#[derive(Default)]
struct DailyBucket {
    requests_count: i64,
    input_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    reasoning_tokens: i64,
    output_tokens: i64,
    cost_by_currency: HashMap<String, f64>,
}

/// Aggregates raw host events into `conversation_usage_daily` buckets keyed by
/// `(usage_date, project_path, provider, model)`.
///
/// `session_projects` attributes events to a project directory by session id; events
/// whose session is unknown are bucketed under the empty project path. Empty
/// placeholder events (all-zero tokens) are dropped, matching the retired per-event
/// ingestion semantics. When multiple currencies are reported for one bucket, the
/// dominant one (largest sum) wins so one numeric column stays unambiguous.
pub fn aggregate_usage_daily_rows(
    tenant_id: &str,
    source_id: &str,
    adapter_id: &str,
    events: &[RawUsageEventInput],
    session_projects: &HashMap<String, String>,
    tz_offset_minutes: i32,
) -> Vec<UsageDailyRow> {
    let mut buckets: HashMap<(String, String, String, String), DailyBucket> = HashMap::new();

    for event in events {
        let input_tokens = event.input_tokens.max(0);
        let cache_read_tokens = event.cache_read_tokens.max(0);
        let cache_write_tokens = event.cache_write_tokens.max(0);
        let reasoning_tokens = event.reasoning_tokens.max(0);
        let output_tokens = event.output_tokens.max(0);
        let total_tokens = input_tokens
            + cache_read_tokens
            + cache_write_tokens
            + reasoning_tokens
            + output_tokens;
        if total_tokens == 0 {
            continue;
        }

        let Some(usage_date) = usage_local_date(&event.timestamp, tz_offset_minutes) else {
            continue;
        };

        let project_path = event
            .session_id
            .as_deref()
            .and_then(|session_id| session_projects.get(session_id))
            .map(|path| path.trim().to_string())
            .unwrap_or_default();

        let key = (
            usage_date,
            project_path,
            event.provider.trim().to_string(),
            event.model.trim().to_string(),
        );
        let bucket = buckets.entry(key).or_default();
        bucket.requests_count += 1;
        bucket.input_tokens += input_tokens;
        bucket.cache_read_tokens += cache_read_tokens;
        bucket.cache_write_tokens += cache_write_tokens;
        bucket.reasoning_tokens += reasoning_tokens;
        bucket.output_tokens += output_tokens;

        if let Some(cost) = event.host_reported_cost.filter(|cost| *cost > 0.0) {
            let currency = event
                .currency
                .as_deref()
                .map(str::trim)
                .filter(|currency| !currency.is_empty())
                .unwrap_or("USD")
                .to_ascii_uppercase();
            *bucket.cost_by_currency.entry(currency).or_insert(0.0) += cost;
        }
    }

    let mut rows: Vec<UsageDailyRow> = buckets
        .into_iter()
        .map(|((usage_date, project_path, provider, model), bucket)| {
            let mut costs: Vec<(String, f64)> = bucket.cost_by_currency.into_iter().collect();
            costs.sort_by(|left, right| {
                right
                    .1
                    .partial_cmp(&left.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.0.cmp(&right.0))
            });
            let dominant = costs.into_iter().next();
            UsageDailyRow {
                tenant_id: tenant_id.to_string(),
                usage_date,
                source_id: source_id.to_string(),
                project_path,
                provider,
                model,
                requests_count: bucket.requests_count,
                input_tokens: bucket.input_tokens,
                cache_read_tokens: bucket.cache_read_tokens,
                cache_write_tokens: bucket.cache_write_tokens,
                reasoning_tokens: bucket.reasoning_tokens,
                output_tokens: bucket.output_tokens,
                host_reported_cost: dominant.as_ref().map(|(_, amount)| *amount),
                host_reported_currency: dominant.map(|(currency, _)| currency),
                adapter_id: adapter_id.to_string(),
                updated_at: String::new(),
            }
        })
        .collect();
    rows.sort_by(|left, right| {
        left.usage_date
            .cmp(&right.usage_date)
            .then_with(|| left.project_path.cmp(&right.project_path))
            .then_with(|| left.provider.cmp(&right.provider))
            .then_with(|| left.model.cmp(&right.model))
    });
    rows
}

/// Earliest `usage_date` in one aggregated batch (the overwrite boundary).
pub fn min_usage_date(rows: &[UsageDailyRow]) -> Option<String> {
    rows.iter()
        .map(|row| row.usage_date.as_str())
        .min()
        .map(str::to_string)
}

/// Loads `project_path` per session for one source, keyed by both the internal id
/// and the external id so adapter-reported session keys resolve either way.
pub async fn load_session_project_paths_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    source_id: &str,
    session_ids: &[String],
) -> StoreResult<HashMap<String, String>> {
    let unique: Vec<String> = session_ids
        .iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut projects = HashMap::new();
    for chunk in unique.chunks(200) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "SELECT id, external_id, project_path FROM conversation_sessions \
             WHERE tenant_id = ? AND source_id = ? \
               AND (id IN ({placeholders}) OR external_id IN ({placeholders}))"
        );
        let mut statement = sqlx::query(AssertSqlSafe(sql))
            .bind(tenant_id)
            .bind(source_id);
        for session_id in chunk {
            statement = statement.bind(session_id);
        }
        for session_id in chunk {
            statement = statement.bind(session_id);
        }
        for row in statement.fetch_all(pool).await? {
            let project_path: Option<String> = row.get("project_path");
            let Some(project_path) = project_path
                .map(|path| path.trim().to_string())
                .filter(|path| !path.is_empty())
            else {
                continue;
            };
            projects.insert(row.get::<String, _>("id"), project_path.clone());
            projects.insert(row.get::<String, _>("external_id"), project_path);
        }
    }
    Ok(projects)
}

/// `(distinct source count, aggregated daily row count)` for the tenant.
pub async fn load_usage_daily_scan_summary_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<(usize, usize)> {
    let row = sqlx::query(
        "SELECT COUNT(DISTINCT source_id) AS sources, COUNT(*) AS rows \
         FROM conversation_usage_daily WHERE tenant_id = ?",
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await?;
    Ok((
        row.get::<i64, _>("sources").max(0) as usize,
        row.get::<i64, _>("rows").max(0) as usize,
    ))
}

#[cfg(test)]
#[path = "usage_daily_repo_tests.rs"]
mod tests;
