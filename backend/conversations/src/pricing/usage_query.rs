use crate::pricing::local_pricing::{LocalPricingResolver, TokenUsage};
use crate::pricing::pricing::{round_money, MatchSource};
use crate::pricing::usage::CurrencyCostDto;
use crate::pricing::usage::UsageDailyTrendBucketDto;
use crate::pricing::usage::UsageDashboardDto;
use crate::pricing::usage::UsageDashboardFilter;
use crate::pricing::usage::UsageDateBreakdownDto;
use crate::pricing::usage::UsageHeroOverviewDto;
use crate::pricing::usage::UsageProjectBreakdownDto;
use crate::pricing::usage::UsageSourceBreakdownDto;
use asset_core::contracts::UNASSIGNED_PROJECT_KEY;
use asset_core::db::StoreResult;
use chrono::{Datelike, Duration, NaiveDate, Utc};
use sqlx::{Row as _, SqlitePool};
use std::collections::{BTreeMap, HashMap};

#[path = "usage_query_models.rs"]
mod usage_query_models;
use usage_query_models::ModelBreakdownAccumulator;

/// Placeholder label in the "by model" breakdown for turns whose `model` is blank.
pub const UNRECORDED_MODEL_LABEL: &str = "未记录模型";

/// One daily bucket projected with its query-time dual-track costs (never persisted).
pub(super) struct LoadedUsageRow {
    usage_date: NaiveDate,
    adapter_id: String,
    source_id: String,
    provider: String,
    model: String,
    requests_count: i64,
    input_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    reasoning_tokens: i64,
    output_tokens: i64,
    total_tokens: i64,
    custom_cost: Option<f64>,
    custom_cost_basis: String,
    api_cost: Option<f64>,
    api_cost_basis: String,
}

/// One aggregated bucket read straight from `conversation_turns.usage_json`.
///
/// The SQL groups by local day / source / project / adapter / provider / model, so
/// one row is already a bucket; only the cost still has to be computed in memory.
pub(super) struct LoadedTurnUsageRow {
    usage_date: NaiveDate,
    adapter_id: String,
    source_id: String,
    project_path: String,
    provider: String,
    model: String,
    requests_count: i64,
    input_tokens: i64,
    cache_read_tokens: i64,
    cache_write_tokens: i64,
    reasoning_tokens: i64,
    output_tokens: i64,
    #[cfg_attr(not(test), allow(dead_code))]
    has_host_cost: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    host_reported_cost: Option<f64>,
    #[cfg_attr(not(test), allow(dead_code))]
    host_reported_currency: Option<String>,
}

/// Converts a local calendar-day range into the four textual bounds used by the
/// `conversation_turns` query: a coarse string range widened by ±14h (so any RFC3339
/// offset still falls inside while the partial index stays usable) plus the exact
/// UTC bounds compared with `julianday`.
fn utc_bounds_for_local_days(
    start_date_local: NaiveDate,
    end_date_local: NaiveDate,
    tz_offset_minutes: i32,
) -> (String, String, String, String) {
    let offset = Duration::minutes(tz_offset_minutes as i64);
    let start_utc = start_date_local
        .and_hms_opt(0, 0, 0)
        .expect("midnight is always valid")
        - offset;
    let end_utc = (end_date_local + Duration::days(1))
        .and_hms_opt(0, 0, 0)
        .expect("midnight is always valid")
        - offset;
    const FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";
    (
        (start_utc - Duration::hours(14)).format(FORMAT).to_string(),
        (end_utc + Duration::hours(14)).format(FORMAT).to_string(),
        start_utc.format(FORMAT).to_string(),
        end_utc.format(FORMAT).to_string(),
    )
}

/// Static bucket query kept in one place so the covering-index plan can be asserted
/// in tests against the exact SQL the dashboard runs.
pub(super) const USAGE_TURN_ROWS_SQL: &str = r#"
        WITH scoped AS (
            SELECT t.started_at AS started_at,
                   t.session_id AS session_id,
                   t.model AS model,
                   COALESCE(json_extract(t.usage_json, '$.p'), '') AS provider,
                   CAST(json_extract(t.usage_json, '$.in') AS INTEGER) AS input_tokens,
                   CAST(json_extract(t.usage_json, '$.cr') AS INTEGER) AS cache_read_tokens,
                   CAST(json_extract(t.usage_json, '$.cw') AS INTEGER) AS cache_write_tokens,
                   CAST(json_extract(t.usage_json, '$.re') AS INTEGER) AS reasoning_tokens,
                   CAST(json_extract(t.usage_json, '$.out') AS INTEGER) AS output_tokens,
                   json_extract(t.usage_json, '$.hc') AS host_reported_cost,
                   json_extract(t.usage_json, '$.hcur') AS host_reported_currency
            FROM conversation_turns t
            WHERE t.usage_json IS NOT NULL
              AND t.started_at >= ?1
              AND t.started_at < ?2
              AND julianday(t.started_at) >= julianday(?3)
              AND julianday(t.started_at) < julianday(?4)
        )
        SELECT date(scoped.started_at, printf('%+d minutes', ?5)) AS usage_date,
               s.source_id AS source_id,
               COALESCE(s.project_path, '') AS project_path,
               s.adapter_id AS adapter_id,
               scoped.provider AS provider,
               scoped.model AS model,
               CASE WHEN scoped.host_reported_cost IS NULL THEN 0 ELSE 1 END AS has_host_cost,
               scoped.host_reported_currency AS host_reported_currency,
               COUNT(*) AS requests_count,
               SUM(scoped.input_tokens) AS input_tokens,
               SUM(scoped.cache_read_tokens) AS cache_read_tokens,
               SUM(scoped.cache_write_tokens) AS cache_write_tokens,
               SUM(scoped.reasoning_tokens) AS reasoning_tokens,
               SUM(scoped.output_tokens) AS output_tokens,
               SUM(scoped.host_reported_cost) AS host_reported_cost
        FROM scoped
        JOIN conversation_sessions s ON s.session_id = scoped.session_id
        GROUP BY 1, 2, 3, 4, 5, 6, 7, 8
        "#;

/// Loads usage buckets from `conversation_turns.usage_json`.
///
/// The projection deliberately never touches `prompt` / `process` / `response`: the
/// partial index `idx_conversation_turns_usage` covers every column read here, so the
/// scan stays an index-only range scan even for large conversation tables.
pub(super) async fn load_usage_turn_rows_sqlx(
    pool: &SqlitePool,
    start_date_local: NaiveDate,
    end_date_local: NaiveDate,
    tz_offset_minutes: i32,
) -> StoreResult<Vec<LoadedTurnUsageRow>> {
    let (coarse_start, coarse_end, exact_start, exact_end) =
        utc_bounds_for_local_days(start_date_local, end_date_local, tz_offset_minutes);
    let rows = sqlx::query(USAGE_TURN_ROWS_SQL)
        .bind(&coarse_start)
        .bind(&coarse_end)
        .bind(&exact_start)
        .bind(&exact_end)
        .bind(tz_offset_minutes as i64)
        .fetch_all(pool)
        .await?;

    Ok(rows
        .into_iter()
        .map(|row| LoadedTurnUsageRow {
            usage_date: NaiveDate::parse_from_str(
                row.get::<String, _>("usage_date").as_str(),
                "%Y-%m-%d",
            )
            .unwrap_or(start_date_local),
            adapter_id: row.get::<String, _>("adapter_id"),
            source_id: row.get::<String, _>("source_id"),
            project_path: row.get::<String, _>("project_path"),
            provider: row.get::<String, _>("provider"),
            model: row
                .try_get::<Option<String>, _>("model")
                .ok()
                .flatten()
                .unwrap_or_default(),
            requests_count: optional_i64(&row, "requests_count"),
            input_tokens: optional_i64(&row, "input_tokens"),
            cache_read_tokens: optional_i64(&row, "cache_read_tokens"),
            cache_write_tokens: optional_i64(&row, "cache_write_tokens"),
            reasoning_tokens: optional_i64(&row, "reasoning_tokens"),
            output_tokens: optional_i64(&row, "output_tokens"),
            has_host_cost: optional_i64(&row, "has_host_cost") != 0,
            host_reported_cost: row
                .try_get::<Option<f64>, _>("host_reported_cost")
                .ok()
                .flatten(),
            host_reported_currency: row
                .try_get::<Option<String>, _>("host_reported_currency")
                .ok()
                .flatten(),
        })
        .collect())
}

/// `SUM` / `json_extract` yield `NULL` for absent keys (and for a whole column when
/// every turn in a bucket omits it), so every counter collapses to zero.
fn optional_i64(row: &sqlx::sqlite::SqliteRow, column: &str) -> i64 {
    row.try_get::<Option<i64>, _>(column)
        .ok()
        .flatten()
        .unwrap_or(0)
}

fn resolve_date_range(
    filter: &UsageDashboardFilter,
    tz_offset_duration: Duration,
) -> (NaiveDate, NaiveDate, bool) {
    let today_local = (Utc::now() + tz_offset_duration).date_naive();
    resolve_date_range_at(filter, today_local)
}

fn resolve_date_range_at(
    filter: &UsageDashboardFilter,
    today_local: NaiveDate,
) -> (NaiveDate, NaiveDate, bool) {
    let is_custom = filter.time_range.as_deref() == Some("custom")
        || filter.start_date.is_some()
        || filter.end_date.is_some();

    if is_custom {
        let mut parsed_start = filter
            .start_date
            .as_deref()
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        let mut parsed_end = filter
            .end_date
            .as_deref()
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        if parsed_start.is_none() && parsed_end.is_none() {
            parsed_start = Some(today_local - Duration::days(6));
            parsed_end = Some(today_local);
        } else if parsed_start.is_none() {
            parsed_start = Some(parsed_end.unwrap() - Duration::days(6));
        } else if parsed_end.is_none() {
            parsed_end = Some(today_local);
        }
        let mut start = parsed_start.unwrap();
        let mut end = parsed_end.unwrap();
        if start > end {
            std::mem::swap(&mut start, &mut end);
        }
        return (start, end, false);
    }

    match filter.time_range.as_deref().unwrap_or("last_7_days") {
        "today" => (today_local, today_local, false),
        "last_7_days" => (today_local - Duration::days(6), today_local, false),
        "last_30_days" => (today_local - Duration::days(29), today_local, false),
        "last_90_days" => (today_local - Duration::days(89), today_local, false),
        "this_month" => (
            NaiveDate::from_ymd_opt(today_local.year(), today_local.month(), 1).unwrap(),
            today_local,
            false,
        ),
        "all_time" => (
            NaiveDate::from_ymd_opt(1970, 1, 1).unwrap(),
            today_local,
            true,
        ),
        _ => (today_local - Duration::days(6), today_local, false),
    }
}

/// Track A · Pure custom CNY cost of one bucket (`custom_*` only, zero fallback to API
/// and never overridden by `host_reported_cost`).
fn custom_cost_for_bucket(
    model: &str,
    tokens: TokenUsage,
    resolver: &LocalPricingResolver,
) -> (Option<f64>, String) {
    if model.trim().is_empty() {
        return (None, "none".to_string());
    }
    let Some(resolved) = resolver.resolve_custom(model) else {
        return (None, "none".to_string());
    };
    if resolved.match_source == MatchSource::Ignored {
        return (Some(0.0), "ignored".to_string());
    }
    (
        Some(resolved.prices.cost_cny(&tokens)),
        "user_custom".to_string(),
    )
}

/// Track B · Pure API CNY cost of one bucket (`api_raw_*` → bundled seed).
fn api_cost_for_bucket(
    provider: &str,
    model: &str,
    tokens: TokenUsage,
    resolver: &LocalPricingResolver,
) -> (Option<f64>, String) {
    if model.trim().is_empty() {
        return (None, "none".to_string());
    }
    let Some(resolved) = resolver.resolve_api(provider, model) else {
        return (None, "none".to_string());
    };
    if resolved.match_source == MatchSource::Ignored {
        return (Some(0.0), "ignored".to_string());
    }
    if !resolved.prices.has_price() {
        return (None, "none".to_string());
    }
    (
        Some(resolved.prices.cost_cny(&tokens)),
        "catalog_estimated".to_string(),
    )
}

fn optional_cny_costs(amount: f64, covered: bool) -> Vec<CurrencyCostDto> {
    if !covered {
        return Vec::new();
    }
    vec![CurrencyCostDto {
        currency: "CNY".to_string(),
        amount: round_money(amount),
    }]
}

pub async fn query_usage_dashboard_sqlx<RP, NK, ND>(
    pool: &SqlitePool,
    filter: &UsageDashboardFilter,
    registered_roots: &[String],
    resolve_project: RP,
    normalize_app_kind: NK,
    app_display_name: ND,
) -> StoreResult<UsageDashboardDto>
where
    RP: Fn(&str, &[String]) -> Option<String>,
    NK: Fn(&str) -> Option<&'static str>,
    ND: Fn(&str) -> Option<&'static str>,
{
    let tz_offset_duration = Duration::minutes(filter.timezone_offset_minutes.unwrap_or(0) as i64);
    let (start_date_local, end_date_local, is_all_time) =
        resolve_date_range(filter, tz_offset_duration);

    // Pricing inputs are loaded exactly once; every bucket below is costed in memory.
    // A storage failure here must surface as an error: silently substituting the
    // bundled rate / an empty resolver would reprice every model without telling
    // the user.
    let usd_to_cny_rate = super::pricing_repo::load_usd_to_cny_rate_sqlx(pool).await?;
    let resolver =
        super::local_pricing_repo::load_local_pricing_resolver_sqlx(pool, usd_to_cny_rate).await?;

    let turn_rows = load_usage_turn_rows_sqlx(
        pool,
        start_date_local,
        end_date_local,
        filter.timezone_offset_minutes.unwrap_or(0),
    )
    .await?;

    let sources_meta_rows = sqlx::query("SELECT id, name, adapter_id FROM conversation_streams")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let mut source_name_map = HashMap::new();
    for row in sources_meta_rows {
        let id: String = row.get("id");
        let name: String = row.get("name");
        source_name_map.insert(id, name);
    }

    let adapter_meta_rows = sqlx::query("SELECT id, name, app_kind FROM conversation_adapters")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    let mut adapter_meta_map: HashMap<String, (String, Option<String>)> = HashMap::new();
    for row in adapter_meta_rows {
        let id: String = row.get("id");
        let name: String = row.get("name");
        let app_kind: Option<String> = row.try_get("app_kind").ok().flatten();
        adapter_meta_map.insert(id, (name, app_kind));
    }

    let target_project_filter = filter
        .project_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(|path| {
            if path == UNASSIGNED_PROJECT_KEY {
                UNASSIGNED_PROJECT_KEY.to_string()
            } else {
                resolve_project(path, registered_roots).unwrap_or_else(|| path.to_string())
            }
        });
    let target_model = filter
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty());

    let mut total_tokens = 0i64;
    let mut total_input = 0i64;
    let mut total_output = 0i64;
    let mut cache_read_tokens = 0i64;
    let mut cache_write_tokens = 0i64;
    let mut reasoning_tokens = 0i64;
    let mut requests_count = 0i64;
    let mut total_cost_cny = 0.0f64;
    let mut total_cost_covered = false;
    let mut total_api_cost_cny = 0.0f64;
    let mut total_api_cost_covered = false;
    let mut cost_covered_tokens = 0i64;
    let mut cost_covered_requests = 0i64;

    #[derive(Default)]
    struct DailyAgg {
        total_tokens: i64,
        requests: i64,
        input_tokens: i64,
        output_tokens: i64,
        cache_tokens: i64,
        cost: f64,
        cost_covered: bool,
        api_cost: f64,
        api_cost_covered: bool,
    }

    let mut daily_map: BTreeMap<NaiveDate, DailyAgg> = BTreeMap::new();
    if !is_all_time {
        let mut cursor = start_date_local;
        while cursor <= end_date_local {
            daily_map.insert(cursor, DailyAgg::default());
            cursor += Duration::days(1);
        }
    }

    let mut model_acc = ModelBreakdownAccumulator::new();

    struct SourceAgg {
        adapter_id: String,
        requests: i64,
        total_tokens: i64,
        input_tokens: i64,
        output_tokens: i64,
        cache_tokens: i64,
        cost: f64,
        cost_covered: bool,
        api_cost: f64,
        api_cost_covered: bool,
    }
    let mut source_map: HashMap<String, SourceAgg> = HashMap::new();

    struct ProjectAgg {
        display_name: String,
        is_unassigned: bool,
        requests: i64,
        total_tokens: i64,
        input_tokens: i64,
        output_tokens: i64,
        cache_tokens: i64,
        cost: f64,
        cost_covered: bool,
        api_cost: f64,
        api_cost_covered: bool,
    }
    let mut project_map: HashMap<String, ProjectAgg> = HashMap::new();
    let mut project_cache: HashMap<String, Option<String>> = HashMap::new();

    for turn in &turn_rows {
        // Every filter below is applied in memory so the SQL stays a static,
        // index-friendly template (dynamic predicates would defeat the partial index).
        if let Some(source_id) = filter.source_id.as_deref() {
            if turn.source_id != source_id {
                continue;
            }
        }
        if let Some(adapter_id) = filter.adapter_id.as_deref() {
            if turn.adapter_id != adapter_id {
                continue;
            }
        }

        let (project_key, display_name, is_unassigned) = if !turn.project_path.trim().is_empty() {
            let raw = turn.project_path.as_str();
            let resolved = project_cache
                .entry(raw.to_string())
                .or_insert_with(|| resolve_project(raw, registered_roots));
            match resolved {
                Some(path) => {
                    let name = std::path::Path::new(path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or(path)
                        .to_string();
                    (path.clone(), name, false)
                }
                None => (
                    UNASSIGNED_PROJECT_KEY.to_string(),
                    "未分配项目".to_string(),
                    true,
                ),
            }
        } else {
            (
                UNASSIGNED_PROJECT_KEY.to_string(),
                "未分配项目".to_string(),
                true,
            )
        };

        if let Some(target) = target_model {
            let trimmed_model = turn.model.trim();
            let resolved_base = if trimmed_model.is_empty() {
                None
            } else {
                resolver.resolve_base_model_id(trimmed_model)
            };
            let matches = (trimmed_model.is_empty() && target == UNRECORDED_MODEL_LABEL)
                || turn.model == target
                || resolved_base.as_deref() == Some(target);
            if !matches {
                continue;
            }
        }

        let tokens = TokenUsage {
            input: turn.input_tokens.max(0),
            cache_read: turn.cache_read_tokens.max(0),
            cache_write: turn.cache_write_tokens.max(0),
            reasoning: turn.reasoning_tokens.max(0),
            output: turn.output_tokens.max(0),
        };
        let (custom_cost, custom_cost_basis) =
            custom_cost_for_bucket(&turn.model, tokens, &resolver);
        let (api_cost, api_cost_basis) =
            api_cost_for_bucket(&turn.provider, &turn.model, tokens, &resolver);
        let row = LoadedUsageRow {
            usage_date: turn.usage_date,
            adapter_id: turn.adapter_id.clone(),
            source_id: turn.source_id.clone(),
            provider: turn.provider.clone(),
            model: turn.model.clone(),
            requests_count: turn.requests_count.max(0),
            input_tokens: turn.input_tokens.max(0),
            cache_read_tokens: turn.cache_read_tokens.max(0),
            cache_write_tokens: turn.cache_write_tokens.max(0),
            reasoning_tokens: turn.reasoning_tokens.max(0),
            output_tokens: turn.output_tokens.max(0),
            total_tokens: (turn.input_tokens
                + turn.cache_read_tokens
                + turn.cache_write_tokens
                + turn.reasoning_tokens
                + turn.output_tokens)
                .max(0),
            custom_cost,
            custom_cost_basis,
            api_cost,
            api_cost_basis,
        };
        // Summary total track ("预估费用"): custom (including explicit 0) takes precedence,
        // otherwise fall back to API cost; absent on both tracks stays uncovered.
        let effective_summary_cost = row.custom_cost.or(row.api_cost);
        let covered = effective_summary_cost.is_some();
        let api_covered = row.api_cost.is_some();

        {
            let project = project_map
                .entry(project_key.clone())
                .or_insert_with(|| ProjectAgg {
                    display_name,
                    is_unassigned,
                    requests: 0,
                    total_tokens: 0,
                    input_tokens: 0,
                    output_tokens: 0,
                    cache_tokens: 0,
                    cost: 0.0,
                    cost_covered: false,
                    api_cost: 0.0,
                    api_cost_covered: false,
                });
            project.requests += row.requests_count;
            project.total_tokens += row.total_tokens;
            project.input_tokens +=
                row.input_tokens + row.cache_read_tokens + row.cache_write_tokens;
            project.output_tokens += row.reasoning_tokens + row.output_tokens;
            project.cache_tokens += row.cache_read_tokens + row.cache_write_tokens;
            if let Some(cost) = effective_summary_cost {
                project.cost += cost;
                project.cost_covered = true;
            }
            if let Some(api_cost) = row.api_cost {
                project.api_cost += api_cost;
                project.api_cost_covered = true;
            }
        }

        if let Some(target) = target_project_filter.as_deref() {
            if project_key != target {
                continue;
            }
        }

        total_tokens += row.total_tokens;
        total_input += row.input_tokens + row.cache_read_tokens + row.cache_write_tokens;
        total_output += row.reasoning_tokens + row.output_tokens;
        cache_read_tokens += row.cache_read_tokens;
        cache_write_tokens += row.cache_write_tokens;
        reasoning_tokens += row.reasoning_tokens;
        requests_count += row.requests_count;
        if let Some(cost) = effective_summary_cost {
            total_cost_cny += cost;
            total_cost_covered = true;
            cost_covered_tokens += row.total_tokens;
            cost_covered_requests += row.requests_count;
        }
        if let Some(api_cost) = row.api_cost {
            total_api_cost_cny += api_cost;
            total_api_cost_covered = true;
        }

        let day = daily_map.entry(row.usage_date).or_default();
        day.total_tokens += row.total_tokens;
        day.requests += row.requests_count;
        day.input_tokens += row.input_tokens + row.cache_read_tokens + row.cache_write_tokens;
        day.output_tokens += row.reasoning_tokens + row.output_tokens;
        day.cache_tokens += row.cache_read_tokens + row.cache_write_tokens;
        if let Some(cost) = effective_summary_cost {
            day.cost += cost;
            day.cost_covered = true;
        }
        if let Some(api_cost) = row.api_cost {
            day.api_cost += api_cost;
            day.api_cost_covered = true;
        }

        model_acc.record_row(&resolver, &row);

        let source = source_map
            .entry(row.source_id.clone())
            .or_insert_with(|| SourceAgg {
                adapter_id: row.adapter_id.clone(),
                requests: 0,
                total_tokens: 0,
                input_tokens: 0,
                output_tokens: 0,
                cache_tokens: 0,
                cost: 0.0,
                cost_covered: false,
                api_cost: 0.0,
                api_cost_covered: false,
            });
        source.requests += row.requests_count;
        source.total_tokens += row.total_tokens;
        source.input_tokens += row.input_tokens + row.cache_read_tokens + row.cache_write_tokens;
        source.output_tokens += row.reasoning_tokens + row.output_tokens;
        source.cache_tokens += row.cache_read_tokens + row.cache_write_tokens;
        if covered {
            source.cost += effective_summary_cost.unwrap_or(0.0);
            source.cost_covered = true;
        }
        if api_covered {
            source.api_cost += row.api_cost.unwrap_or(0.0);
            source.api_cost_covered = true;
        }
    }

    let cost_coverage_ratio = if total_tokens > 0 {
        cost_covered_tokens as f64 / total_tokens as f64
    } else {
        1.0
    };

    let hero = UsageHeroOverviewDto {
        total_tokens,
        total_input_tokens: total_input,
        total_output_tokens: total_output,
        cache_read_tokens,
        cache_write_tokens,
        reasoning_tokens,
        requests_count,
        costs_by_currency: optional_cny_costs(total_cost_cny, total_cost_covered),
        api_costs_by_currency: optional_cny_costs(total_api_cost_cny, total_api_cost_covered),
        cost_covered_tokens,
        cost_coverage_ratio,
        cost_covered_requests,
    };

    let daily_trend = daily_map
        .into_iter()
        .map(|(date, day)| UsageDailyTrendBucketDto {
            date: date.format("%Y-%m-%d").to_string(),
            total_tokens: day.total_tokens,
            requests_count: day.requests,
            input_tokens: day.input_tokens,
            output_tokens: day.output_tokens,
            cache_tokens: day.cache_tokens,
            costs_by_currency: optional_cny_costs(day.cost, day.cost_covered),
            api_costs_by_currency: optional_cny_costs(day.api_cost, day.api_cost_covered),
        })
        .collect::<Vec<_>>();

    let models = model_acc.into_sorted_dtos();

    let mut sources = source_map
        .into_iter()
        .map(|(source_id, agg)| {
            let source_name = source_name_map
                .get(&source_id)
                .cloned()
                .unwrap_or_else(|| source_id.clone());
            let (adapter_name, declared_app_kind) = adapter_meta_map
                .get(&agg.adapter_id)
                .map(|(name, kind)| (Some(name.as_str()), kind.as_deref()))
                .unwrap_or((None, None));
            let app_kind =
                resolve_source_app_kind(&agg.adapter_id, declared_app_kind, &normalize_app_kind);
            let app_name = resolve_source_app_name(
                &agg.adapter_id,
                &app_kind,
                adapter_name,
                &app_display_name,
            );
            UsageSourceBreakdownDto {
                adapter_id: agg.adapter_id,
                app_kind,
                source_id,
                source_name,
                app_name,
                requests_count: agg.requests,
                total_tokens: agg.total_tokens,
                input_tokens: agg.input_tokens,
                output_tokens: agg.output_tokens,
                cache_tokens: agg.cache_tokens,
                costs_by_currency: optional_cny_costs(agg.cost, agg.cost_covered),
                api_costs_by_currency: optional_cny_costs(agg.api_cost, agg.api_cost_covered),
                status: "active".to_string(),
            }
        })
        .collect::<Vec<_>>();
    sources.sort_by_key(|item| std::cmp::Reverse(item.total_tokens));

    let mut projects = project_map
        .into_iter()
        .map(|(project_path, agg)| UsageProjectBreakdownDto {
            project_path,
            display_name: agg.display_name,
            is_unassigned: agg.is_unassigned,
            requests_count: agg.requests,
            total_tokens: agg.total_tokens,
            input_tokens: agg.input_tokens,
            output_tokens: agg.output_tokens,
            cache_tokens: agg.cache_tokens,
            costs_by_currency: optional_cny_costs(agg.cost, agg.cost_covered),
            api_costs_by_currency: optional_cny_costs(agg.api_cost, agg.api_cost_covered),
        })
        .collect::<Vec<_>>();
    projects.sort_by_key(|item| std::cmp::Reverse(item.total_tokens));

    let mut dates = daily_trend
        .iter()
        .filter(|day| day.requests_count > 0 || day.total_tokens > 0)
        .map(|day| UsageDateBreakdownDto {
            date: day.date.clone(),
            requests_count: day.requests_count,
            total_tokens: day.total_tokens,
            input_tokens: day.input_tokens,
            output_tokens: day.output_tokens,
            cache_tokens: day.cache_tokens,
            costs_by_currency: day.costs_by_currency.clone(),
            api_costs_by_currency: day.api_costs_by_currency.clone(),
        })
        .collect::<Vec<_>>();
    dates.reverse();

    Ok(UsageDashboardDto {
        hero,
        daily_trend,
        models,
        sources,
        projects,
        dates,
    })
}

fn resolve_source_app_kind(
    adapter_id: &str,
    declared_app_kind: Option<&str>,
    normalize_app_kind: &impl Fn(&str) -> Option<&'static str>,
) -> String {
    if let Some(declared) = declared_app_kind
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return normalize_app_kind(declared)
            .map(str::to_string)
            .unwrap_or_else(|| declared.to_string());
    }
    if let Some(canonical) = normalize_app_kind(adapter_id) {
        return canonical.to_string();
    }
    adapter_id.to_string()
}

fn resolve_source_app_name(
    adapter_id: &str,
    resolved_app_kind: &str,
    adapter_manifest_name: Option<&str>,
    app_display_name: &impl Fn(&str) -> Option<&'static str>,
) -> String {
    if let Some(canonical_name) = app_display_name(resolved_app_kind) {
        return canonical_name.to_string();
    }
    if let Some(manifest_name) = adapter_manifest_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return manifest_name.to_string();
    }
    adapter_id.to_string()
}

#[cfg(test)]
#[path = "usage_query_tests.rs"]
mod tests;
