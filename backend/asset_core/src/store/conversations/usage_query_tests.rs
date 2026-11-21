use super::*;
use crate::backend::store::conversations::usage_daily_repo::{
    replace_usage_daily_for_source_since_sqlx, UsageDailyRow,
};
use crate::backend::store::Database;

struct TestDb {
    database: Database,
    path: std::path::PathBuf,
}

impl TestDb {
    async fn open() -> Self {
        let path = std::env::temp_dir().join(format!(
            "assetiweave-usage-query-test-{}.sqlite",
            uuid::Uuid::new_v4()
        ));
        let database = Database::open_initialized_async(&path)
            .await
            .expect("open test database");
        Self { database, path }
    }

    fn pool(&self) -> &sqlx::SqlitePool {
        self.database.pool()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        std::fs::remove_file(&self.path).ok();
    }
}

fn daily_row(
    source_id: &str,
    date: &str,
    provider: &str,
    model: &str,
    requests: i64,
    input_tokens: i64,
) -> UsageDailyRow {
    let mut row = UsageDailyRow::new("default", date, source_id, "", provider, model);
    row.requests_count = requests;
    row.input_tokens = input_tokens;
    row.adapter_id = "adapter-1".to_string();
    row
}

async fn seed_daily(pool: &sqlx::SqlitePool, source_id: &str, rows: &[UsageDailyRow]) {
    replace_usage_daily_for_source_since_sqlx(pool, "default", source_id, "2020-01-01", rows)
        .await
        .expect("seed daily rows");
}

fn custom_range_filter(start: &str, end: &str) -> UsageDashboardFilter {
    UsageDashboardFilter {
        time_range: Some("custom".to_string()),
        start_date: Some(start.to_string()),
        end_date: Some(end.to_string()),
        timezone_offset_minutes: Some(0),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dashboard_scan_status_uses_metadata_and_daily_row_counts() {
    let db = TestDb::open().await;
    let pool = db.pool();

    crate::backend::store::conversations::set_pricing_metadata_sqlx(
        pool,
        "default",
        "last_usage_scan_at",
        "2026-01-02T03:04:05Z",
    )
    .await
    .expect("set scan metadata");
    seed_daily(
        pool,
        "claude-src-1",
        &[
            daily_row("claude-src-1", "2026-01-01", "anthropic", "claude", 1, 10),
            daily_row("claude-src-1", "2026-01-02", "anthropic", "claude", 1, 10),
        ],
    )
    .await;

    let dashboard = query_usage_dashboard_sqlx(
        pool,
        "default",
        &custom_range_filter("2026-01-01", "2026-01-31"),
    )
    .await
    .expect("query dashboard");

    assert_eq!(dashboard.scan_status.scanned_sources_count, 1);
    assert_eq!(
        dashboard.scan_status.total_events_count, 2,
        "scan status reports aggregated daily rows"
    );
    assert_eq!(
        dashboard.scan_status.last_scanned_at.as_deref(),
        Some("2026-01-02T03:04:05Z")
    );
    assert!(dashboard.scan_status.source_diagnostics.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn dashboard_model_filter_expands_base_model_to_raw_model_names() {
    let db = TestDb::open().await;
    let pool = db.pool();

    seed_daily(
        pool,
        "xiaomi-src-1",
        &[
            daily_row(
                "xiaomi-src-1",
                "2026-01-02",
                "xiaomi",
                "mimo-v2.5-free",
                1,
                1000,
            ),
            daily_row("xiaomi-src-1", "2026-01-02", "openai", "gpt-4o", 1, 1000),
        ],
    )
    .await;

    let filter = UsageDashboardFilter {
        model: Some("mimo-v2.5".to_string()),
        ..custom_range_filter("2026-01-01", "2026-01-31")
    };
    let dashboard = query_usage_dashboard_sqlx(pool, "default", &filter)
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.hero.requests_count, 1);
    let model = dashboard
        .models
        .iter()
        .find(|model| model.model == "mimo-v2.5")
        .expect("base model bucket must be present");
    assert_eq!(model.raw_models, vec!["mimo-v2.5-free".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn dashboard_project_filter_only_keeps_matching_daily_rows() {
    let db = TestDb::open().await;
    let pool = db.pool();

    let mut attributed = daily_row("src-1", "2026-01-02", "openai", "gpt-4o", 3, 3000);
    attributed.project_path = "/repo/alpha".to_string();
    let mut other = daily_row("src-1", "2026-01-02", "openai", "gpt-4o", 5, 5000);
    other.project_path = "/repo/beta".to_string();
    seed_daily(pool, "src-1", &[attributed, other]).await;

    let filter = UsageDashboardFilter {
        project_path: Some("/repo/alpha".to_string()),
        ..custom_range_filter("2026-01-01", "2026-01-31")
    };
    let dashboard = query_usage_dashboard_sqlx(pool, "default", &filter)
        .await
        .expect("query dashboard");

    assert_eq!(dashboard.hero.requests_count, 3);
    assert_eq!(dashboard.hero.total_tokens, 3000);
}

#[tokio::test(flavor = "multi_thread")]
async fn dashboard_surfaces_pricing_storage_failure_instead_of_defaulting() {
    let db = TestDb::open().await;
    let pool = db.pool();

    sqlx::query("DROP TABLE model_pricing_metadata")
        .execute(pool)
        .await
        .expect("drop pricing metadata");

    let result = query_usage_dashboard_sqlx(
        pool,
        "default",
        &custom_range_filter("2026-01-01", "2026-01-31"),
    )
    .await;
    assert!(
        result.is_err(),
        "a storage failure must be surfaced, not silently repriced at bundled defaults"
    );
}
