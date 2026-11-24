use super::*;
use crate::backend::store::conversations::local_model_binding_repo::{
    upsert_local_model_binding_sqlx, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    set_local_model_price_locked_sqlx, upsert_local_override_price_sqlx, LocalOverridePrice,
};
use crate::backend::store::conversations::set_pricing_metadata_sqlx;
use crate::backend::store::conversations::usage_turn_repo::load_distinct_usage_provider_models_sqlx;
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "default";

fn filter(start: &str, end: &str, tz_offset_minutes: i32) -> UsageDashboardFilter {
    UsageDashboardFilter {
        time_range: Some("custom".to_string()),
        start_date: Some(start.to_string()),
        end_date: Some(end.to_string()),
        timezone_offset_minutes: Some(tz_offset_minutes),
        ..Default::default()
    }
}

async fn seed_session(
    pool: &SqlitePool,
    id: &str,
    source_id: &str,
    adapter_id: &str,
    project_path: Option<&str>,
    user_visible: bool,
) {
    sqlx::query(
        "INSERT INTO conversation_sessions (tenant_id, id, source_id, adapter_id, external_id, \
            title, project_path, started_at, updated_at, missing, created_at, imported_at, \
            execution_origin, user_visible) \
         VALUES (?1, ?2, ?3, ?4, ?2, 'S', ?5, '2026-01-01T00:00:00Z', \
            '2026-01-01T00:00:00Z', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', ?6, ?7)",
    )
    .bind(TENANT)
    .bind(id)
    .bind(source_id)
    .bind(adapter_id)
    .bind(project_path)
    .bind(if user_visible { "user" } else { "subagent" })
    .bind(user_visible as i64)
    .execute(pool)
    .await
    .expect("seed session");
}

async fn seed_turn(
    pool: &SqlitePool,
    session_id: &str,
    turn_index: i64,
    started_at: &str,
    model: Option<&str>,
    usage_json: Option<&str>,
) {
    sqlx::query(
        "INSERT INTO conversation_turns (tenant_id, id, session_id, turn_index, prompt, \
            started_at, imported_at, model, usage_json) \
         VALUES (?1, ?2, ?3, ?4, 'q', ?5, '2026-01-01T00:00:00Z', ?6, ?7)",
    )
    .bind(TENANT)
    .bind(format!("turn-{session_id}-{turn_index}"))
    .bind(session_id)
    .bind(turn_index)
    .bind(started_at)
    .bind(model)
    .bind(usage_json)
    .execute(pool)
    .await
    .expect("seed turn");
}

/// Prices a base model through the user-override path so the test never depends on
/// the bundled catalog (which may or may not know these synthetic model ids).
async fn lock_price(
    pool: &SqlitePool,
    base_model_id: &str,
    input_per_million: f64,
    output_per_million: f64,
) {
    upsert_local_override_price_sqlx(
        pool,
        TENANT,
        base_model_id,
        &LocalOverridePrice {
            currency: "CNY".to_string(),
            input_per_million,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million,
        },
    )
    .await
    .expect("upsert override price");
    set_local_model_price_locked_sqlx(pool, TENANT, base_model_id, true)
        .await
        .expect("lock price");
}

#[tokio::test]
async fn usage_query_plan_is_a_covering_index_scan() {
    let pool = create_test_pool().await;
    let (coarse_start, coarse_end, exact_start, exact_end) = utc_bounds_for_local_days(
        NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
        NaiveDate::from_ymd_opt(2026, 1, 31).unwrap(),
        0,
    );

    let explain_sql = format!("EXPLAIN QUERY PLAN {USAGE_TURN_ROWS_SQL}");
    let rows = sqlx::query(sqlx::AssertSqlSafe(explain_sql))
        .bind(TENANT)
        .bind(&coarse_start)
        .bind(&coarse_end)
        .bind(&exact_start)
        .bind(&exact_end)
        .bind(0i64)
        .fetch_all(&pool)
        .await
        .expect("explain query plan");

    let details = rows
        .into_iter()
        .map(|row| row.get::<String, _>("detail"))
        .collect::<Vec<_>>();
    assert!(
        details
            .iter()
            .any(|detail| detail.contains("USING COVERING INDEX idx_conversation_turns_usage")),
        "turn usage query must scan the partial covering index, got {details:?}"
    );
}

#[tokio::test]
async fn dashboard_aggregates_turns_across_days_sources_projects_and_models() {
    let pool = create_test_pool().await;
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    lock_price(&pool, "beta-model", 10.0, 20.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        TENANT,
        "alpha-model-2026",
        "acme",
        LocalBindingAction::Rebind,
        Some("alpha-model"),
    )
    .await
    .expect("bind alpha-model-2026");

    seed_session(
        &pool,
        "alpha-session",
        "src-a",
        "claude-code",
        Some("/repo/alpha"),
        true,
    )
    .await;
    // 子代理会话：user_visible = 0，用量必须照常计入。
    seed_session(
        &pool,
        "beta-session",
        "src-b",
        "codex",
        Some("/repo/beta"),
        false,
    )
    .await;

    seed_turn(
        &pool,
        "alpha-session",
        0,
        "2026-01-01T10:00:00Z",
        Some("alpha-model-2026"),
        Some(r#"{"in":1000000,"p":"acme"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "alpha-session",
        1,
        "2026-01-02T10:00:00Z",
        Some("alpha-model-2026"),
        Some(r#"{"in":500000,"out":100000,"p":"acme"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "beta-session",
        0,
        "2026-01-01T12:00:00Z",
        Some("beta-model"),
        Some(r#"{"in":2000000,"p":"beta-inc"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "beta-session",
        1,
        "2026-01-03T12:00:00Z",
        Some("gamma-model"),
        Some(r#"{"in":1000,"out":500,"p":"beta-inc"}"#),
    )
    .await;
    // 没有 usage_json 的轮次不是用量事实。
    seed_turn(
        &pool,
        "beta-session",
        2,
        "2026-01-03T13:00:00Z",
        Some("beta-model"),
        None,
    )
    .await;

    let dashboard =
        query_usage_dashboard_sqlx(&pool, TENANT, &filter("2026-01-01", "2026-01-03", 0))
            .await
            .expect("query dashboard");

    let hero = &dashboard.hero;
    assert_eq!(hero.requests_count, 4);
    assert_eq!(hero.total_tokens, 3_601_500);
    assert_eq!(hero.total_input_tokens, 3_501_000);
    assert_eq!(hero.total_output_tokens, 100_500);
    assert_eq!(hero.cache_read_tokens, 0);
    assert_eq!(hero.cache_write_tokens, 0);
    assert_eq!(hero.reasoning_tokens, 0);
    assert_eq!(hero.costs_by_currency[0].amount, 190.0);
    assert_eq!(hero.cost_covered_tokens, 3_600_000);
    assert_eq!(hero.cost_covered_requests, 3);
    assert!((hero.cost_coverage_ratio - 3_600_000.0 / 3_601_500.0).abs() < 1e-9);

    let daily = dashboard
        .daily_trend
        .iter()
        .map(|day| {
            (
                day.date.as_str(),
                day.requests_count,
                day.total_tokens,
                day.costs_by_currency[0].amount,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        daily,
        vec![
            ("2026-01-01", 2, 3_000_000, 120.0),
            ("2026-01-02", 1, 600_000, 70.0),
            ("2026-01-03", 1, 1_500, 0.0),
        ]
    );

    let models = dashboard
        .models
        .iter()
        .map(|model| {
            (
                model.model.as_str(),
                model.requests_count,
                model.total_tokens,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        models,
        vec![
            ("beta-model", 1, 2_000_000),
            ("alpha-model", 2, 1_600_000),
            ("gamma-model", 1, 1_500),
        ]
    );

    let merged = dashboard
        .models
        .iter()
        .find(|model| model.model == "alpha-model")
        .expect("base model bucket");
    assert_eq!(merged.raw_models, vec!["alpha-model-2026".to_string()]);
    assert_eq!(merged.matched_model_id.as_deref(), Some("alpha-model"));
    assert_eq!(merged.provider, "acme");
    assert_eq!(merged.cost, Some(170.0));
    assert_eq!(merged.unit_price_per_million, Some(100.0));

    let unpriced = dashboard
        .models
        .iter()
        .find(|model| model.model == "gamma-model")
        .expect("unpriced model bucket");
    assert_eq!(unpriced.cost, None);
    assert_eq!(unpriced.cost_basis, "none");

    let sources = dashboard
        .sources
        .iter()
        .map(|source| {
            (
                source.source_id.as_str(),
                source.adapter_id.as_str(),
                source.requests_count,
                source.total_tokens,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sources,
        vec![
            ("src-b", "codex", 2, 2_001_500),
            ("src-a", "claude-code", 2, 1_600_000),
        ]
    );

    let projects = dashboard
        .projects
        .iter()
        .map(|project| (project.display_name.as_str(), project.total_tokens))
        .collect::<Vec<_>>();
    assert_eq!(projects, vec![("beta", 2_001_500), ("alpha", 1_600_000)]);

    let dates = dashboard
        .dates
        .iter()
        .map(|date| date.date.as_str())
        .collect::<Vec<_>>();
    assert_eq!(dates, vec!["2026-01-03", "2026-01-02", "2026-01-01"]);
}

#[tokio::test]
async fn dashboard_date_bucket_follows_timezone_without_changing_totals() {
    let pool = create_test_pool().await;
    seed_session(&pool, "tz-session", "src-a", "claude-code", None, true).await;
    seed_turn(
        &pool,
        "tz-session",
        0,
        "2026-01-01T20:00:00Z",
        Some("alpha-model"),
        Some(r#"{"in":1000,"out":200,"p":"acme"}"#),
    )
    .await;

    let utc = query_usage_dashboard_sqlx(&pool, TENANT, &filter("2025-12-31", "2026-01-03", 0))
        .await
        .expect("utc dashboard");
    let shanghai =
        query_usage_dashboard_sqlx(&pool, TENANT, &filter("2025-12-31", "2026-01-03", 480))
            .await
            .expect("shanghai dashboard");

    assert_eq!(utc.dates[0].date, "2026-01-01");
    assert_eq!(shanghai.dates[0].date, "2026-01-02");
    assert_eq!(utc.hero.requests_count, shanghai.hero.requests_count);
    assert_eq!(utc.hero.total_tokens, shanghai.hero.total_tokens);
    assert_eq!(utc.hero.total_tokens, 1200);
}

#[tokio::test]
async fn dashboard_costs_host_reported_ignored_and_unpriced_buckets() {
    let pool = create_test_pool().await;
    set_pricing_metadata_sqlx(&pool, TENANT, "usd_to_cny_rate", "7.0")
        .await
        .expect("set rate");
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        TENANT,
        "alpha-model-2026",
        "acme",
        LocalBindingAction::Rebind,
        Some("alpha-model"),
    )
    .await
    .expect("bind alpha-model-2026");
    upsert_local_model_binding_sqlx(
        &pool,
        TENANT,
        "ignored-model",
        "acme",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("ignore model");

    seed_session(&pool, "cost-session", "src-a", "claude-code", None, true).await;
    seed_turn(
        &pool,
        "cost-session",
        0,
        "2026-01-02T10:00:00Z",
        Some("alpha-model-2026"),
        Some(r#"{"in":1000,"p":"acme","hc":2.0,"hcur":"USD"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "cost-session",
        1,
        "2026-01-02T11:00:00Z",
        Some("ignored-model"),
        Some(r#"{"in":500,"p":"acme"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "cost-session",
        2,
        "2026-01-02T12:00:00Z",
        Some("unknown-model"),
        Some(r#"{"in":200,"p":"acme"}"#),
    )
    .await;

    let dashboard =
        query_usage_dashboard_sqlx(&pool, TENANT, &filter("2026-01-01", "2026-01-31", 0))
            .await
            .expect("query dashboard");

    assert_eq!(dashboard.hero.requests_count, 3);
    assert_eq!(dashboard.hero.total_tokens, 1700);
    // 2.0 USD × 7.0；ignored 记 0；无价桶不进入费用覆盖。
    assert_eq!(dashboard.hero.costs_by_currency[0].amount, 14.0);
    assert_eq!(dashboard.hero.cost_covered_tokens, 1500);
    assert_eq!(dashboard.hero.cost_covered_requests, 2);
    assert!((dashboard.hero.cost_coverage_ratio - 1500.0 / 1700.0).abs() < 1e-9);

    let host = dashboard
        .models
        .iter()
        .find(|model| model.model == "alpha-model")
        .expect("host reported bucket");
    assert_eq!(host.cost, Some(14.0));
    assert_eq!(host.cost_basis, "host_reported");

    let ignored = dashboard
        .models
        .iter()
        .find(|model| model.model == "ignored-model")
        .expect("ignored bucket");
    assert_eq!(ignored.cost, Some(0.0));
    assert_eq!(ignored.cost_basis, "ignored");

    let unpriced = dashboard
        .models
        .iter()
        .find(|model| model.model == "unknown-model")
        .expect("unpriced bucket");
    assert_eq!(unpriced.cost, None);
    assert_eq!(unpriced.cost_basis, "none");
}

#[tokio::test]
async fn dashboard_keeps_host_costs_separated_by_currency_and_from_catalog_pricing() {
    let pool = create_test_pool().await;
    set_pricing_metadata_sqlx(&pool, TENANT, "usd_to_cny_rate", "7.0")
        .await
        .expect("set rate");
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    lock_price(&pool, "beta-model", 100.0, 200.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        TENANT,
        "alpha-model-2026",
        "acme",
        LocalBindingAction::Rebind,
        Some("alpha-model"),
    )
    .await
    .expect("bind alpha-model-2026");
    upsert_local_model_binding_sqlx(
        &pool,
        TENANT,
        "beta-model-2026",
        "beta-inc",
        LocalBindingAction::Rebind,
        Some("beta-model"),
    )
    .await
    .expect("bind beta-model-2026");

    seed_session(&pool, "mixed-session", "src-a", "claude-code", None, true).await;
    // 同一天、同一来源、同一模型，但宿主费用币种不同：必须拆成两个桶各自换算。
    seed_turn(
        &pool,
        "mixed-session",
        0,
        "2026-01-02T10:00:00Z",
        Some("alpha-model-2026"),
        Some(r#"{"in":1000,"p":"acme","hc":2.0,"hcur":"USD"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "mixed-session",
        1,
        "2026-01-02T11:00:00Z",
        Some("alpha-model-2026"),
        Some(r#"{"in":1000,"p":"acme","hc":10.0,"hcur":"CNY"}"#),
    )
    .await;
    // 同一天、同一模型的宿主费用轮与纯 Token 轮：必须拆开，纯 Token 轮仍走目录价。
    seed_turn(
        &pool,
        "mixed-session",
        2,
        "2026-01-02T12:00:00Z",
        Some("beta-model-2026"),
        Some(r#"{"in":1000,"p":"beta-inc","hc":5.0,"hcur":"USD"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "mixed-session",
        3,
        "2026-01-02T13:00:00Z",
        Some("beta-model-2026"),
        Some(r#"{"in":1000,"p":"beta-inc"}"#),
    )
    .await;

    // SQL 层先验证桶的切分：币种与「是否宿主上报」都进入分组键。
    let day = NaiveDate::from_ymd_opt(2026, 1, 2).unwrap();
    let rows = load_usage_turn_rows_sqlx(&pool, TENANT, day, day, 0)
        .await
        .expect("load turn rows");
    let mut buckets = rows
        .iter()
        .map(|row| {
            (
                row.model.clone(),
                row.has_host_cost,
                row.host_reported_currency.clone(),
                row.host_reported_cost,
                row.requests_count,
            )
        })
        .collect::<Vec<_>>();
    buckets.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    assert_eq!(
        buckets,
        vec![
            (
                "alpha-model-2026".to_string(),
                true,
                Some("CNY".to_string()),
                Some(10.0),
                1
            ),
            (
                "alpha-model-2026".to_string(),
                true,
                Some("USD".to_string()),
                Some(2.0),
                1
            ),
            ("beta-model-2026".to_string(), false, None, None, 1),
            (
                "beta-model-2026".to_string(),
                true,
                Some("USD".to_string()),
                Some(5.0),
                1
            ),
        ]
    );

    let dashboard =
        query_usage_dashboard_sqlx(&pool, TENANT, &filter("2026-01-01", "2026-01-31", 0))
            .await
            .expect("query dashboard");

    // 2 USD × 7 + 10 CNY + 5 USD × 7 + 1000 Token × ¥100/M = 14 + 10 + 35 + 0.1
    assert_eq!(dashboard.hero.costs_by_currency[0].amount, 59.1);

    let alpha = dashboard
        .models
        .iter()
        .find(|model| model.model == "alpha-model")
        .expect("alpha bucket");
    assert_eq!(alpha.cost, Some(24.0));
    assert_eq!(alpha.cost_basis, "host_reported");

    let beta = dashboard
        .models
        .iter()
        .find(|model| model.model == "beta-model")
        .expect("beta bucket");
    assert_eq!(beta.cost, Some(35.1));
}

#[tokio::test]
async fn dashboard_surfaces_pricing_storage_failure_instead_of_defaulting() {
    let pool = create_test_pool().await;
    sqlx::query("DROP TABLE model_pricing_metadata")
        .execute(&pool)
        .await
        .expect("drop pricing metadata");

    let result =
        query_usage_dashboard_sqlx(&pool, TENANT, &filter("2026-01-01", "2026-01-31", 0)).await;
    assert!(
        result.is_err(),
        "a storage failure must be surfaced, not silently repriced at bundled defaults"
    );
}

#[tokio::test]
async fn dashboard_filters_apply_to_sources_adapters_models_and_projects() {
    let pool = create_test_pool().await;
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    lock_price(&pool, "beta-model", 10.0, 20.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        TENANT,
        "alpha-model-2026",
        "acme",
        LocalBindingAction::Rebind,
        Some("alpha-model"),
    )
    .await
    .expect("bind alpha-model-2026");

    seed_session(
        &pool,
        "s-a",
        "src-a",
        "adapter-a",
        Some("/repo/alpha"),
        true,
    )
    .await;
    seed_session(&pool, "s-b", "src-b", "adapter-b", Some("/repo/beta"), true).await;
    seed_turn(
        &pool,
        "s-a",
        0,
        "2026-01-02T10:00:00Z",
        Some("alpha-model-2026"),
        Some(r#"{"in":1000000,"p":"acme"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "s-b",
        0,
        "2026-01-02T10:00:00Z",
        Some("beta-model"),
        Some(r#"{"in":2000000,"p":"beta-inc"}"#),
    )
    .await;

    let by_source = query_usage_dashboard_sqlx(
        &pool,
        TENANT,
        &UsageDashboardFilter {
            source_id: Some("src-a".to_string()),
            ..filter("2026-01-01", "2026-01-31", 0)
        },
    )
    .await
    .expect("source filter");
    assert_eq!(by_source.hero.requests_count, 1);
    assert_eq!(by_source.hero.total_tokens, 1_000_000);

    let by_adapter = query_usage_dashboard_sqlx(
        &pool,
        TENANT,
        &UsageDashboardFilter {
            adapter_id: Some("adapter-b".to_string()),
            ..filter("2026-01-01", "2026-01-31", 0)
        },
    )
    .await
    .expect("adapter filter");
    assert_eq!(by_adapter.hero.requests_count, 1);
    assert_eq!(by_adapter.hero.total_tokens, 2_000_000);

    // 命中底座模型 id 也必须匹配到原始模型名。
    let by_base_model = query_usage_dashboard_sqlx(
        &pool,
        TENANT,
        &UsageDashboardFilter {
            model: Some("alpha-model".to_string()),
            ..filter("2026-01-01", "2026-01-31", 0)
        },
    )
    .await
    .expect("model filter");
    assert_eq!(by_base_model.hero.requests_count, 1);
    assert_eq!(by_base_model.hero.total_tokens, 1_000_000);
    assert_eq!(by_base_model.models.len(), 1);
    assert_eq!(by_base_model.models[0].model, "alpha-model");

    let by_project = query_usage_dashboard_sqlx(
        &pool,
        TENANT,
        &UsageDashboardFilter {
            project_path: Some("/repo/beta".to_string()),
            ..filter("2026-01-01", "2026-01-31", 0)
        },
    )
    .await
    .expect("project filter");
    assert_eq!(by_project.hero.requests_count, 1);
    assert_eq!(by_project.hero.total_tokens, 2_000_000);
}

#[tokio::test]
async fn distinct_usage_models_only_reads_turns_with_usage() {
    let pool = create_test_pool().await;
    seed_session(&pool, "model-session", "src-a", "claude-code", None, true).await;
    seed_turn(
        &pool,
        "model-session",
        0,
        "2026-01-02T10:00:00Z",
        Some("gpt-5"),
        Some(r#"{"in":10,"p":"openai"}"#),
    )
    .await;
    seed_turn(
        &pool,
        "model-session",
        1,
        "2026-01-02T11:00:00Z",
        Some("gpt-5"),
        Some(r#"{"in":1,"p":"openai"}"#),
    )
    .await;
    // 缺 provider：按空串归组。
    seed_turn(
        &pool,
        "model-session",
        2,
        "2026-01-02T12:00:00Z",
        Some("claude-x"),
        Some(r#"{"in":3}"#),
    )
    .await;
    // 没有用量或模型名空的轮次不参与查价。
    seed_turn(
        &pool,
        "model-session",
        3,
        "2026-01-02T13:00:00Z",
        Some("unused-model"),
        None,
    )
    .await;
    seed_turn(
        &pool,
        "model-session",
        4,
        "2026-01-02T14:00:00Z",
        Some("   "),
        Some(r#"{"in":1,"p":"openai"}"#),
    )
    .await;

    let rows = load_distinct_usage_provider_models_sqlx(&pool, TENANT)
        .await
        .expect("distinct models");
    let pairs = rows
        .into_iter()
        .map(|row| (row.provider, row.model))
        .collect::<Vec<_>>();
    assert_eq!(
        pairs,
        vec![
            (String::new(), "claude-x".to_string()),
            ("openai".to_string(), "gpt-5".to_string()),
        ]
    );
}

#[test]
fn resolve_date_range_defaults_to_last_7_days_and_preserves_30_days() {
    let today = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();

    let default_range = resolve_date_range_at(&UsageDashboardFilter::default(), today);
    assert_eq!(
        default_range,
        (NaiveDate::from_ymd_opt(2026, 11, 17).unwrap(), today, false)
    );

    let last_7 = resolve_date_range_at(
        &UsageDashboardFilter {
            time_range: Some("last_7_days".to_string()),
            ..Default::default()
        },
        today,
    );
    assert_eq!(last_7, default_range);

    let last_30 = resolve_date_range_at(
        &UsageDashboardFilter {
            time_range: Some("last_30_days".to_string()),
            ..Default::default()
        },
        today,
    );
    assert_eq!(
        last_30,
        (NaiveDate::from_ymd_opt(2026, 10, 25).unwrap(), today, false)
    );
}
