use super::*;
use crate::backend::store::conversations::local_model_binding_repo::{
    upsert_local_model_binding_sqlx, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    set_local_model_price_locked_sqlx, upsert_local_override_price_sqlx,
    upsert_local_ref_price_sqlx, LocalOverridePrice, LocalReferencePrice,
};
use crate::backend::store::conversations::set_pricing_metadata_sqlx;
use crate::backend::store::conversations::usage_turn_repo::load_distinct_usage_provider_models_sqlx;
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "default";

async fn query_dashboard(
    pool: &SqlitePool,
    filter: &UsageDashboardFilter,
) -> StoreResult<UsageDashboardDto> {
    query_usage_dashboard_sqlx(
        pool,
        filter,
        &[],
        |path, roots| {
            crate::backend::infrastructure::project_path::resolve_project_directory(path, roots)
        },
        crate::backend::infrastructure::app_registry::normalize_app_kind,
        crate::backend::infrastructure::app_registry::display_name,
    )
    .await
}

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
    let (sid, tail) =
        crate::backend::domain::conversations::id::split_session_id_for_storage(id, source_id, id);
    sqlx::query(
        "INSERT INTO conversation_sessions (session_id, id_hash_tail, source_id, adapter_id, external_id, \
            title, project_path, started_at, updated_at, missing, created_at, imported_at, \
            execution_origin, user_visible) \
         VALUES (?1, ?2, ?3, ?4, ?5, 'S', ?6, '2026-01-01T00:00:00Z', \
            '2026-01-01T00:00:00Z', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', ?7, ?8)",
    )
    .bind(sid.as_slice())
    .bind(tail.as_slice())
    .bind(source_id)
    .bind(adapter_id)
    .bind(id)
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
    let sid: Vec<u8> = sqlx::query_scalar(
        "SELECT session_id FROM conversation_sessions WHERE external_id = ?1 LIMIT 1",
    )
    .bind(session_id)
    .fetch_one(pool)
    .await
    .expect("resolve seeded session_id");
    let id_key = (turn_index as u64).to_be_bytes();
    let content_hash = [turn_index as u8; 32];
    sqlx::query(
        "INSERT INTO conversation_turns (session_id, turn_index, id_key, \
            started_at, imported_at, model, usage_json, content_hash) \
         VALUES (?1, ?2, ?3, ?4, '2026-01-01T00:00:00Z', ?5, ?6, ?7)",
    )
    .bind(sid.as_slice())
    .bind(turn_index)
    .bind(id_key.as_slice())
    .bind(started_at)
    .bind(model)
    .bind(usage_json)
    .bind(content_hash.as_slice())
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
    set_local_model_price_locked_sqlx(pool, base_model_id, true)
        .await
        .expect("lock price");
}

/// Seeds `turns` identical usage turns for one raw model and returns the next free
/// turn index, so a test can build per-model request counts.
async fn seed_usage_turns(
    pool: &SqlitePool,
    session_id: &str,
    mut turn_index: i64,
    model: &str,
    turns: i64,
    input_tokens: i64,
) -> i64 {
    for _ in 0..turns {
        seed_turn(
            pool,
            session_id,
            turn_index,
            "2026-02-02T10:00:00Z",
            Some(model),
            Some(&format!(r#"{{"in":{input_tokens},"p":"google"}}"#)),
        )
        .await;
        turn_index += 1;
    }
    turn_index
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
            .any(|detail| detail.contains("USING INDEX idx_conversation_turns_started_at"))
            && details
                .iter()
                .any(|detail| detail.contains("USING PRIMARY KEY (session_id=?)"))
            && details.iter().all(|detail| !detail.contains("SCAN ")),
        "turn usage query must use started_at partial index and clustered PK with zero SCAN, got {details:?}"
    );
}

#[tokio::test]
async fn dashboard_aggregates_turns_across_days_sources_projects_and_models() {
    let pool = create_test_pool().await;
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    lock_price(&pool, "beta-model", 10.0, 20.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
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

    let dashboard = query_dashboard(&pool, &filter("2026-01-01", "2026-01-03", 0))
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

    let utc = query_dashboard(&pool, &filter("2025-12-31", "2026-01-03", 0))
        .await
        .expect("utc dashboard");
    let shanghai = query_dashboard(&pool, &filter("2025-12-31", "2026-01-03", 480))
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
    set_pricing_metadata_sqlx(&pool, "usd_to_cny_rate", "7.0")
        .await
        .expect("set rate");
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        "alpha-model-2026",
        "acme",
        LocalBindingAction::Rebind,
        Some("alpha-model"),
    )
    .await
    .expect("bind alpha-model-2026");
    upsert_local_model_binding_sqlx(
        &pool,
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

    let dashboard = query_dashboard(&pool, &filter("2026-01-01", "2026-01-31", 0))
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
    set_pricing_metadata_sqlx(&pool, "usd_to_cny_rate", "7.0")
        .await
        .expect("set rate");
    lock_price(&pool, "alpha-model", 100.0, 200.0).await;
    lock_price(&pool, "beta-model", 100.0, 200.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        "alpha-model-2026",
        "acme",
        LocalBindingAction::Rebind,
        Some("alpha-model"),
    )
    .await
    .expect("bind alpha-model-2026");
    upsert_local_model_binding_sqlx(
        &pool,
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
    let rows = load_usage_turn_rows_sqlx(&pool, day, day, 0)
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

    let dashboard = query_dashboard(&pool, &filter("2026-01-01", "2026-01-31", 0))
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

    let result = query_dashboard(&pool, &filter("2026-01-01", "2026-01-31", 0)).await;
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

    let by_source = query_dashboard(
        &pool,
        &UsageDashboardFilter {
            source_id: Some("src-a".to_string()),
            ..filter("2026-01-01", "2026-01-31", 0)
        },
    )
    .await
    .expect("source filter");
    assert_eq!(by_source.hero.requests_count, 1);
    assert_eq!(by_source.hero.total_tokens, 1_000_000);

    let by_adapter = query_dashboard(
        &pool,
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
    let by_base_model = query_dashboard(
        &pool,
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

    let by_project = query_dashboard(
        &pool,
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

    let rows = load_distinct_usage_provider_models_sqlx(&pool)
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

/// 未定价模型也必须按「阶段 1 归并底座」合并：四个写法只应出现一行。
#[tokio::test]
async fn dashboard_merges_unpriced_model_variants_into_one_base_bucket() {
    let pool = create_test_pool().await;
    seed_session(&pool, "neon-session", "src-a", "claude-code", None, true).await;
    let mut turn_index = 0;
    for (model, turns) in [
        ("Gemini 4 Neon (High)", 4),
        ("Gemini 4 Neon (XHigh)", 3),
        ("gemini-4-neon-high", 2),
        ("gemini-4-neon-xhigh", 1),
    ] {
        turn_index = seed_usage_turns(&pool, "neon-session", turn_index, model, turns, 1000).await;
    }

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.models.len(), 1, "{:?}", dashboard.models);
    let merged = &dashboard.models[0];
    assert_eq!(merged.model, "gemini-4-neon");
    assert_eq!(merged.matched_model_id.as_deref(), Some("gemini-4-neon"));
    assert_eq!(merged.requests_count, 10);
    assert_eq!(merged.cost, None);
    assert_eq!(merged.cost_basis, "none");
    assert_eq!(
        merged.raw_models,
        vec![
            "Gemini 4 Neon (High)".to_string(),
            "Gemini 4 Neon (XHigh)".to_string(),
            "gemini-4-neon-high".to_string(),
            "gemini-4-neon-xhigh".to_string(),
        ]
    );
}

/// 展示名形态的价格行不得把模型拆出独立桶：价格查找只能从规范底座出发。
#[tokio::test]
async fn dashboard_ignores_non_canonical_pricing_rows_when_bucketing() {
    let pool = create_test_pool().await;
    lock_price(&pool, "gemini-4-neon (high)", 500.0, 1000.0).await;
    seed_session(&pool, "neon-session", "src-a", "claude-code", None, true).await;
    let mut turn_index = 0;
    for (model, turns) in [("Gemini 4 Neon (High)", 2), ("gemini-4-neon-xhigh", 1)] {
        turn_index = seed_usage_turns(&pool, "neon-session", turn_index, model, turns, 1000).await;
    }

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.models.len(), 1, "{:?}", dashboard.models);
    let merged = &dashboard.models[0];
    assert_eq!(merged.model, "gemini-4-neon");
    assert_eq!(merged.matched_model_id.as_deref(), Some("gemini-4-neon"));
    assert_eq!(merged.cost, None);
    assert_eq!(merged.cost_basis, "none");
}

/// 规范底座有价时，所有变体共用同一份价格。
#[tokio::test]
async fn dashboard_prices_every_variant_of_a_priced_base() {
    let pool = create_test_pool().await;
    lock_price(&pool, "gemini-4-neon", 100.0, 200.0).await;
    seed_session(&pool, "neon-session", "src-a", "claude-code", None, true).await;
    let mut turn_index = 0;
    for (model, turns) in [
        ("Gemini 4 Neon (High)", 4),
        ("Gemini 4 Neon (XHigh)", 3),
        ("gemini-4-neon-high", 2),
        ("gemini-4-neon-xhigh", 1),
    ] {
        turn_index = seed_usage_turns(&pool, "neon-session", turn_index, model, turns, 1000).await;
    }

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.models.len(), 1, "{:?}", dashboard.models);
    let merged = &dashboard.models[0];
    assert_eq!(merged.model, "gemini-4-neon");
    assert_eq!(merged.matched_model_id.as_deref(), Some("gemini-4-neon"));
    assert_eq!(merged.requests_count, 10);
    assert_eq!(merged.cost_basis, "catalog_estimated");
    // 10 × 1000 Token × ¥100/M = ¥1.00
    assert_eq!(merged.cost, Some(1.0));
    assert_eq!(merged.unit_price_per_million, Some(100.0));
    assert_eq!(merged.raw_models.len(), 4);
}

/// 被 ignore 的原始写法独立成桶，不并入其它写法归并出的底座。
#[tokio::test]
async fn dashboard_keeps_ignored_raw_model_in_its_own_bucket() {
    let pool = create_test_pool().await;
    lock_price(&pool, "gemini-4-neon", 100.0, 200.0).await;
    upsert_local_model_binding_sqlx(
        &pool,
        "gemini-4-neon-xhigh",
        "google",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("ignore variant");
    seed_session(&pool, "neon-session", "src-a", "claude-code", None, true).await;
    let mut turn_index = 0;
    for (model, turns) in [("Gemini 4 Neon (High)", 2), ("gemini-4-neon-xhigh", 1)] {
        turn_index = seed_usage_turns(&pool, "neon-session", turn_index, model, turns, 1000).await;
    }

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.models.len(), 2, "{:?}", dashboard.models);
    let merged = dashboard
        .models
        .iter()
        .find(|model| model.model == "gemini-4-neon")
        .expect("merged bucket");
    assert_eq!(merged.requests_count, 2);
    assert_eq!(merged.raw_models, vec!["Gemini 4 Neon (High)".to_string()]);

    let ignored = dashboard
        .models
        .iter()
        .find(|model| model.model == "gemini-4-neon-xhigh")
        .expect("ignored bucket");
    assert_eq!(ignored.requests_count, 1);
    assert_eq!(ignored.matched_model_id, None);
    assert_eq!(ignored.cost, Some(0.0));
    assert_eq!(ignored.cost_basis, "ignored");
    assert_eq!(ignored.unit_price_per_million, Some(0.0));
    assert_eq!(ignored.raw_models, vec!["gemini-4-neon-xhigh".to_string()]);
}

/// 脏文本无法归并，只能各自独立成桶且不冒充任何底座。
#[tokio::test]
async fn dashboard_keeps_dirty_model_names_unmerged() {
    let pool = create_test_pool().await;
    seed_session(&pool, "dirty-session", "src-a", "claude-code", None, true).await;
    let dirty_quoted = "bad \"model\" name";
    let dirty_newline = "line one\nline two";
    seed_usage_turns(&pool, "dirty-session", 0, dirty_quoted, 1, 100).await;
    seed_usage_turns(&pool, "dirty-session", 1, dirty_newline, 1, 100).await;

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.models.len(), 2, "{:?}", dashboard.models);
    for raw in [dirty_quoted, dirty_newline] {
        let bucket = dashboard
            .models
            .iter()
            .find(|model| model.model == raw)
            .unwrap_or_else(|| panic!("missing dirty bucket {raw:?}"));
        assert_eq!(bucket.matched_model_id, None, "{raw:?}");
        assert_eq!(bucket.cost, None, "{raw:?}");
        assert_eq!(bucket.cost_basis, "none", "{raw:?}");
        assert_eq!(bucket.raw_models, vec![raw.to_string()], "{raw:?}");
    }
}

fn usage_row_with_basis(model: &str, cost_basis: &str, requests: i64) -> LoadedUsageRow {
    LoadedUsageRow {
        usage_date: NaiveDate::from_ymd_opt(2026, 2, 2).unwrap(),
        adapter_id: "claude-code".to_string(),
        source_id: "src-a".to_string(),
        provider: "google".to_string(),
        model: model.to_string(),
        requests_count: requests,
        input_tokens: 0,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        reasoning_tokens: 0,
        output_tokens: 0,
        total_tokens: 0,
        cost: 0.0,
        cost_basis: cost_basis.to_string(),
        api_cost: 0.0,
        api_cost_basis: cost_basis.to_string(),
    }
}

/// 同一底座下同时存在宿主费用与目录估价时，桶级 `cost_basis` 不得依赖行到达顺序。
#[test]
fn model_breakdown_cost_basis_is_order_independent() {
    let resolver = LocalPricingResolver::new(7.0, Vec::new(), Vec::new());
    let catalog = usage_row_with_basis("gemini-4-neon", "catalog_estimated", 1);
    let host = usage_row_with_basis("gemini-4-neon", "host_reported", 1);

    let mut forward = ModelBreakdownAccumulator::new();
    forward.record_row(&resolver, &catalog, 0.1, 0.2);
    forward.record_row(&resolver, &host, 10.0, 0.3);

    let mut reverse = ModelBreakdownAccumulator::new();
    reverse.record_row(&resolver, &host, 10.0, 0.3);
    reverse.record_row(&resolver, &catalog, 0.1, 0.2);

    for acc in [forward, reverse] {
        let models = acc.into_sorted_dtos();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].model, "gemini-4-neon");
        assert_eq!(models[0].cost_basis, "host_reported");
        assert_eq!(models[0].cost, Some(10.1));
        assert_eq!(models[0].api_cost_basis, "host_reported");
        assert_eq!(models[0].api_cost, Some(0.5));
    }
}

#[tokio::test]
async fn dashboard_resolves_source_app_kind_and_display_name_with_explicit_override() {
    let pool = create_test_pool().await;

    for (id, name, app_kind) in [
        ("claude-code", "Claude Code", Some("claude")),
        ("codebuddy", "CodeBuddy", Some("codebuddy")),
        ("chatgpt-web", "ChatGPT Web", Some("chatgpt")),
        ("gemini-web", "Gemini Web", Some("gemini")),
        ("qwen-web", "Qwen Web", Some("qwen")),
        ("codex-fork", "Third Party Fork", Some("claude")),
        ("acme-codex-custom", "Acme Custom Agent", None),
    ] {
        sqlx::query(
            "INSERT INTO conversation_adapters (
                id, name, kind, version, enabled, trust_state,
                capabilities, input_kinds, card_kinds_json, app_kind, created_at, updated_at
             ) VALUES (?1, ?2, 'external', '1.0.0', 1, 'built_in',
                '[\"read_session\"]', '[\"directory\"]', '[]', ?3,
                '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        )
        .bind(id)
        .bind(name)
        .bind(app_kind)
        .execute(&pool)
        .await
        .expect("insert adapter");

        let source_id = format!("src-{id}");
        let session_id = format!("sess-{id}");
        seed_session(&pool, &session_id, &source_id, id, None, true).await;
        seed_usage_turns(&pool, &session_id, 0, "alpha-model", 1, 100).await;
    }

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    let by_adapter: std::collections::HashMap<&str, (&str, &str)> = dashboard
        .sources
        .iter()
        .map(|s| {
            (
                s.adapter_id.as_str(),
                (s.app_kind.as_str(), s.app_name.as_str()),
            )
        })
        .collect();

    assert_eq!(
        by_adapter.get("claude-code"),
        Some(&("claude", "Claude Code"))
    );
    assert_eq!(
        by_adapter.get("codebuddy"),
        Some(&("codebuddy", "CodeBuddy"))
    );
    assert_eq!(by_adapter.get("chatgpt-web"), Some(&("chatgpt", "ChatGPT")));
    assert_eq!(by_adapter.get("gemini-web"), Some(&("gemini", "Gemini")));
    assert_eq!(by_adapter.get("qwen-web"), Some(&("qwen", "Qwen")));
    // Explicit app_kind overrides adapter_id alias heuristics.
    assert_eq!(
        by_adapter.get("codex-fork"),
        Some(&("claude", "Claude Code"))
    );
    // Unknown adapter does not fall into fragile substring `contains("codex")`.
    assert_eq!(
        by_adapter.get("acme-codex-custom"),
        Some(&("acme-codex-custom", "Acme Custom Agent"))
    );
}

#[tokio::test]
async fn dashboard_separates_estimated_cost_and_api_reference_cost() {
    let pool = create_test_pool().await;
    set_pricing_metadata_sqlx(&pool, "usd_to_cny_rate", "7.0")
        .await
        .expect("set rate");

    // 1. claude-sonnet：API 参考价 3 USD/M (¥21/M)，手动锁定免费 ¥0/M
    upsert_local_ref_price_sqlx(
        &pool,
        "claude-sonnet",
        &LocalReferencePrice {
            provider: "anthropic".to_string(),
            source_channel: Some("test".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(3.0),
            output_per_million: Some(15.0),
            ..Default::default()
        },
    )
    .await
    .expect("upsert claude ref");
    lock_price(&pool, "claude-sonnet", 0.0, 0.0).await;

    // 2. gpt-custom：API 参考价 ¥10/M，手动锁定折扣 ¥5/M
    upsert_local_ref_price_sqlx(
        &pool,
        "gpt-custom",
        &LocalReferencePrice {
            provider: "openai".to_string(),
            source_channel: Some("test".to_string()),
            raw_currency: Some("CNY".to_string()),
            input_per_million: Some(10.0),
            output_per_million: Some(20.0),
            ..Default::default()
        },
    )
    .await
    .expect("upsert gpt ref");
    lock_price(&pool, "gpt-custom", 5.0, 10.0).await;

    // 3. pure-manual：无 API 参考价（且非内置），仅手动锁价 ¥8/M
    lock_price(&pool, "pure-manual", 8.0, 16.0).await;

    seed_session(
        &pool,
        "dual-sess",
        "src-dual",
        "claude-code",
        Some("/work/repo-a"),
        true,
    )
    .await;
    // 宿主上报费用轮（2 USD = ¥14），Token 1M → 预估费用 ¥14，API 理论价 ¥21
    seed_turn(
        &pool,
        "dual-sess",
        0,
        "2026-02-02T10:00:00Z",
        Some("claude-sonnet"),
        Some(r#"{"in":1000000,"p":"anthropic","hc":2.0,"hcur":"USD"}"#),
    )
    .await;
    // 普通轮（1M Token）→ 预估费用 ¥0（锁定免费），API 理论价 ¥21
    seed_turn(
        &pool,
        "dual-sess",
        1,
        "2026-02-02T11:00:00Z",
        Some("claude-sonnet"),
        Some(r#"{"in":1000000,"p":"anthropic"}"#),
    )
    .await;
    // 折扣模型（1M Token）→ 预估费用 ¥5，API 理论价 ¥10
    seed_turn(
        &pool,
        "dual-sess",
        2,
        "2026-02-02T12:00:00Z",
        Some("gpt-custom"),
        Some(r#"{"in":1000000,"p":"openai"}"#),
    )
    .await;
    // 纯手动无参考价模型（1M Token）→ 预估费用 ¥8，API 理论价 None (¥0)
    seed_turn(
        &pool,
        "dual-sess",
        3,
        "2026-02-02T13:00:00Z",
        Some("pure-manual"),
        Some(r#"{"in":1000000,"p":"custom"}"#),
    )
    .await;

    let dashboard = query_dashboard(&pool, &filter("2026-02-01", "2026-02-28", 0))
        .await
        .expect("query dashboard");

    // 预估费用：14 + 0 + 5 + 8 = 27；API 理论价：21 + 21 + 10 + 0 = 52
    assert_eq!(dashboard.hero.costs_by_currency[0].amount, 27.0);
    assert_eq!(dashboard.hero.api_costs_by_currency[0].amount, 52.0);

    let src = &dashboard.sources[0];
    assert_eq!(src.costs_by_currency[0].amount, 27.0);
    assert_eq!(src.api_costs_by_currency[0].amount, 52.0);

    let proj = &dashboard.projects[0];
    assert_eq!(proj.costs_by_currency[0].amount, 27.0);
    assert_eq!(proj.api_costs_by_currency[0].amount, 52.0);

    let day = dashboard
        .dates
        .iter()
        .find(|d| d.date == "2026-02-02")
        .expect("date row");
    assert_eq!(day.costs_by_currency[0].amount, 27.0);
    assert_eq!(day.api_costs_by_currency[0].amount, 52.0);

    let trend_day = dashboard
        .daily_trend
        .iter()
        .find(|d| d.date == "2026-02-02")
        .expect("trend day");
    assert_eq!(trend_day.costs_by_currency[0].amount, 27.0);
    assert_eq!(trend_day.api_costs_by_currency[0].amount, 52.0);

    let claude = dashboard
        .models
        .iter()
        .find(|m| m.model == "claude-sonnet")
        .expect("claude model");
    assert_eq!(claude.cost, Some(14.0));
    assert_eq!(claude.api_cost, Some(42.0));
    assert_eq!(claude.api_cost_basis, "catalog_estimated");
    assert_eq!(claude.unit_price_per_million, Some(0.0));
    assert_eq!(claude.api_unit_price_per_million, Some(21.0));

    let gpt = dashboard
        .models
        .iter()
        .find(|m| m.model == "gpt-custom")
        .expect("gpt model");
    assert_eq!(gpt.cost, Some(5.0));
    assert_eq!(gpt.api_cost, Some(10.0));
    assert_eq!(gpt.api_cost_basis, "catalog_estimated");
    assert_eq!(gpt.unit_price_per_million, Some(5.0));
    assert_eq!(gpt.api_unit_price_per_million, Some(10.0));

    let manual = dashboard
        .models
        .iter()
        .find(|m| m.model == "pure-manual")
        .expect("manual model");
    assert_eq!(manual.cost, Some(8.0));
    assert_eq!(manual.api_cost, None);
    assert_eq!(manual.api_cost_basis, "none");
    assert_eq!(manual.unit_price_per_million, Some(8.0));
    assert_eq!(manual.api_unit_price_per_million, None);
}
