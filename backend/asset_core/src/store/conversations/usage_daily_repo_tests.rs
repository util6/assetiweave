use super::*;
use crate::backend::store::test_support::create_test_pool;

#[tokio::test(flavor = "multi_thread")]
async fn replace_usage_daily_is_atomic_from_min_date_and_keeps_older_rows() {
    let pool = create_test_pool().await;
    let tenant = "t7";

    let mut october = UsageDailyRow::new(tenant, "2026-10-15", "s1", "", "openai", "gpt-4o");
    october.requests_count = 9;
    october.input_tokens = 900;
    replace_usage_daily_for_source_since_sqlx(&pool, tenant, "s1", "2026-10-01", &[october])
        .await
        .expect("seed october");

    let mut nov1 = UsageDailyRow::new(tenant, "2026-11-01", "s1", "/repo/a", "openai", "gpt-4o");
    nov1.requests_count = 1;
    nov1.input_tokens = 10;
    let mut nov2 = UsageDailyRow::new(tenant, "2026-11-02", "s1", "/repo/a", "openai", "gpt-4o");
    nov2.requests_count = 2;
    nov2.input_tokens = 20;
    nov2.host_reported_cost = Some(1.5);
    nov2.host_reported_currency = Some("USD".to_string());
    nov2.adapter_id = "a1".to_string();
    replace_usage_daily_for_source_since_sqlx(&pool, tenant, "s1", "2026-11-01", &[nov1, nov2])
        .await
        .expect("seed november");

    // Replace only buckets on/after 2026-11-02.
    let mut nov2_new =
        UsageDailyRow::new(tenant, "2026-11-02", "s1", "/repo/a", "openai", "gpt-4o");
    nov2_new.requests_count = 7;
    nov2_new.input_tokens = 70;
    nov2_new.adapter_id = "a2".to_string();
    let mut nov3 = UsageDailyRow::new(tenant, "2026-11-03", "s1", "", "openai", "gpt-4o");
    nov3.requests_count = 3;
    nov3.input_tokens = 30;
    let written = replace_usage_daily_for_source_since_sqlx(
        &pool,
        tenant,
        "s1",
        "2026-11-02",
        &[nov2_new, nov3],
    )
    .await
    .expect("replace since");
    assert_eq!(written, 2);

    let rows =
        load_usage_daily_rows_sqlx(&pool, tenant, "2026-10-01", "2026-12-01", None, None, None)
            .await
            .expect("load");
    assert_eq!(rows.len(), 4, "rows: {rows:?}");

    let october = rows
        .iter()
        .find(|r| r.usage_date == "2026-10-15")
        .expect("older row preserved");
    assert_eq!(october.requests_count, 9);

    let nov1 = rows
        .iter()
        .find(|r| r.usage_date == "2026-11-01")
        .expect("older-than-min-date row preserved");
    assert_eq!(nov1.requests_count, 1);

    let nov2 = rows
        .iter()
        .find(|r| r.usage_date == "2026-11-02")
        .expect("replaced row");
    assert_eq!(nov2.requests_count, 7);
    assert_eq!(nov2.input_tokens, 70);
    assert_eq!(nov2.adapter_id, "a2");
    assert_eq!(
        nov2.host_reported_cost, None,
        "replace must overwrite, not accumulate"
    );

    let nov3 = rows
        .iter()
        .find(|r| r.usage_date == "2026-11-03")
        .expect("new row");
    assert_eq!(nov3.project_path, "");

    // Optional filters.
    let filtered = load_usage_daily_rows_sqlx(
        &pool,
        tenant,
        "2026-11-02",
        "2026-11-30",
        Some("s1"),
        Some("/repo/a"),
        Some("gpt-4o"),
    )
    .await
    .expect("load filtered");
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].usage_date, "2026-11-02");
}

#[tokio::test(flavor = "multi_thread")]
async fn replace_usage_daily_rejects_missing_scope_arguments() {
    let pool = create_test_pool().await;
    let row = UsageDailyRow::new("t8", "2026-11-01", "s1", "", "openai", "gpt-4o");

    assert!(replace_usage_daily_for_source_since_sqlx(
        &pool,
        "t8",
        "",
        "2026-11-01",
        &[row.clone()]
    )
    .await
    .is_err());
    assert!(
        replace_usage_daily_for_source_since_sqlx(&pool, "t8", "s1", "  ", &[row])
            .await
            .is_err()
    );
}
