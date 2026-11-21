use super::*;
use crate::backend::store::conversations::{
    get_pricing_metadata_sqlx, load_local_model_bindings_sqlx, load_usage_daily_rows_sqlx,
    set_pricing_metadata_sqlx, LocalBindingAction,
};
use crate::backend::store::test_support::create_test_pool;
use sqlx::{Row as SqlxRow, SqlitePool};

/// Schema as it existed immediately before the #233 convergence migration: the three legacy
/// tables still present, `local_model_pricing` / `local_model_bindings` / `conversation_usage_daily`
/// absent. Applies every bundled migration below `20261122000001` as raw SQL.
async fn create_pre_convergence_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!(
        "assetiweave-legacy-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    crate::backend::store::database::open_pool_migrated_before(&path, 20261122000001)
        .await
        .expect("open pre-convergence pool")
}

struct LegacyCatalogRow<'a> {
    model_id: &'a str,
    provider: &'a str,
    channel: &'a str,
    locked: i64,
    aliases: &'a str,
    cny: [f64; 5],
    raw_currency: &'a str,
    raw: [f64; 2],
}

async fn insert_legacy_catalog(pool: &SqlitePool, tenant: &str, row: LegacyCatalogRow<'_>) {
    sqlx::query(
        r#"
        INSERT INTO model_pricing_catalog (
            tenant_id, model_id, provider, currency,
            input_per_million, cache_read_per_million, cache_write_per_million,
            reasoning_per_million, output_per_million,
            raw_currency, raw_input_per_million, raw_output_per_million,
            source_channel, price_locked, usage_aliases, created_at, updated_at
        ) VALUES (?, ?, ?, 'CNY', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')
        "#,
    )
    .bind(tenant)
    .bind(row.model_id)
    .bind(row.provider)
    .bind(row.cny[0])
    .bind(row.cny[1])
    .bind(row.cny[2])
    .bind(row.cny[3])
    .bind(row.cny[4])
    .bind(row.raw_currency)
    .bind(row.raw[0])
    .bind(row.raw[1])
    .bind(row.channel)
    .bind(row.locked)
    .bind(row.aliases)
    .execute(pool)
    .await
    .expect("seed legacy catalog row");
}

struct LegacyEvent<'a> {
    external_id: &'a str,
    session_id: Option<&'a str>,
    timestamp: &'a str,
    provider: &'a str,
    model: &'a str,
    tokens: [i64; 5],
    host_cost: Option<f64>,
    currency: &'a str,
}

async fn insert_legacy_event(
    pool: &SqlitePool,
    tenant: &str,
    source_id: &str,
    adapter_id: &str,
    event: LegacyEvent<'_>,
) {
    sqlx::query(
        r#"
        INSERT INTO conversation_usage_events (
            tenant_id, source_id, adapter_id, external_event_id, session_id,
            timestamp, provider, model, input_tokens, cache_read_tokens,
            cache_write_tokens, reasoning_tokens, output_tokens, total_tokens,
            host_reported_cost, cost_basis, currency, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'none', ?, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')
        "#,
    )
    .bind(tenant)
    .bind(source_id)
    .bind(adapter_id)
    .bind(event.external_id)
    .bind(event.session_id)
    .bind(event.timestamp)
    .bind(event.provider)
    .bind(event.model)
    .bind(event.tokens[0])
    .bind(event.tokens[1])
    .bind(event.tokens[2])
    .bind(event.tokens[3])
    .bind(event.tokens[4])
    .bind(event.tokens.iter().sum::<i64>())
    .bind(event.host_cost)
    .bind(event.currency)
    .execute(pool)
    .await
    .expect("seed legacy usage event");
}

async fn table_exists(pool: &SqlitePool, name: &str) -> bool {
    sqlx::query("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await
        .expect("query sqlite_master")
        .is_some()
}

#[tokio::test(flavor = "multi_thread")]
async fn migration_backfills_losslessly_and_is_rerunnable() {
    let pool = create_pre_convergence_pool().await;
    let tenant = "t1";

    // Locked override row (magic prefix) + plain reference row for the same base model.
    insert_legacy_catalog(
        &pool,
        tenant,
        LegacyCatalogRow {
            model_id: "__override__::gpt-4o",
            provider: "openai",
            channel: "user_override",
            locked: 1,
            aliases: "[]",
            cny: [10.0, 1.0, 12.0, 5.0, 30.0],
            raw_currency: "USD",
            raw: [1.38, 4.14],
        },
    )
    .await;
    // Only converted CNY prices exist: must fall back to ref_raw_currency = 'CNY'.
    insert_legacy_catalog(
        &pool,
        tenant,
        LegacyCatalogRow {
            model_id: "gpt-4o",
            provider: "openai",
            channel: "litellm",
            locked: 0,
            aliases: "[]",
            cny: [20.0, 2.0, 24.0, 10.0, 60.0],
            raw_currency: "USD",
            raw: [0.0, 0.0],
        },
    )
    .await;
    // Foreign currency but with converted CNY cache/reasoning components: the legacy
    // table has no raw cache columns, so the whole row must fall back to CNY to keep
    // the effective price identical to the pre-upgrade catalog.
    insert_legacy_catalog(
        &pool,
        tenant,
        LegacyCatalogRow {
            model_id: "claude-3-7-sonnet",
            provider: "anthropic",
            channel: "litellm",
            locked: 0,
            aliases: r#"["GPT-4o-Mini-2024-08-06","private-model"]"#,
            cny: [21.75, 2.175, 27.1875, 108.75, 108.75],
            raw_currency: "USD",
            raw: [3.0, 15.0],
        },
    )
    .await;
    // Genuine USD snapshot with no CNY-only components: must stay in its raw currency.
    // Referenced through a rebind alias so it is considered relevant.
    insert_legacy_catalog(
        &pool,
        tenant,
        LegacyCatalogRow {
            model_id: "gemini-2.5-pro",
            provider: "google",
            channel: "litellm",
            locked: 0,
            aliases: r#"["gemini-pro-latest"]"#,
            cny: [14.5, 0.0, 0.0, 0.0, 58.0],
            raw_currency: "USD",
            raw: [2.0, 8.0],
        },
    )
    .await;
    // Never referenced anywhere: must not be migrated.
    insert_legacy_catalog(
        &pool,
        tenant,
        LegacyCatalogRow {
            model_id: "unused-model",
            provider: "openai",
            channel: "litellm",
            locked: 0,
            aliases: "[]",
            cny: [1.0, 0.0, 0.0, 0.0, 2.0],
            raw_currency: "USD",
            raw: [0.1, 0.2],
        },
    )
    .await;
    // Ignore row; `private-model` also appears as a rebind alias above, ignore must win.
    insert_legacy_catalog(
        &pool,
        tenant,
        LegacyCatalogRow {
            model_id: "__ignore__::0123456789abcdef",
            provider: "private",
            channel: "litellm",
            locked: 0,
            aliases: r#"["private-model"]"#,
            cny: [0.0, 0.0, 0.0, 0.0, 0.0],
            raw_currency: "USD",
            raw: [0.0, 0.0],
        },
    )
    .await;

    sqlx::query(
        r#"
        INSERT INTO conversation_sessions (
            tenant_id, id, source_id, adapter_id, external_id, title, project_path,
            missing, created_at, imported_at
        ) VALUES (?, 'ses1', 's1', 'a1', 'ext-1', 'session', '/repo/a', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')
        "#,
    )
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("seed session");

    insert_legacy_event(
        &pool,
        tenant,
        "s1",
        "a1",
        LegacyEvent {
            external_id: "e1",
            session_id: Some("ses1"),
            timestamp: "2026-11-20T10:00:00Z",
            provider: "openai",
            model: "gpt-4o",
            tokens: [100, 10, 5, 2, 50],
            host_cost: None,
            currency: "USD",
        },
    )
    .await;
    insert_legacy_event(
        &pool,
        tenant,
        "s1",
        "a1",
        LegacyEvent {
            external_id: "e2",
            session_id: Some("ses1"),
            timestamp: "2026-11-20T12:00:00Z",
            provider: "openai",
            model: "gpt-4o",
            tokens: [200, 0, 0, 0, 70],
            host_cost: Some(0.5),
            currency: "USD",
        },
    )
    .await;
    insert_legacy_event(
        &pool,
        tenant,
        "s1",
        "a1",
        LegacyEvent {
            external_id: "e3",
            session_id: None,
            timestamp: "2026-11-21T01:00:00Z",
            provider: "anthropic",
            model: "claude-3-7-sonnet",
            tokens: [40, 4, 6, 8, 16],
            host_cost: Some(0.2),
            currency: "USD",
        },
    )
    .await;
    insert_legacy_event(
        &pool,
        tenant,
        "s2",
        "a2",
        LegacyEvent {
            external_id: "e4",
            session_id: None,
            timestamp: "2026-11-20T05:00:00Z",
            provider: "openai",
            model: "claude-3-7-sonnet",
            tokens: [7, 1, 2, 3, 4],
            host_cost: Some(1.0),
            currency: "USD",
        },
    )
    .await;

    sqlx::query(
        r#"
        INSERT INTO conversation_usage_source_states (
            tenant_id, source_id, adapter_id, last_success_scan_at,
            created_at, updated_at
        ) VALUES (?, 's1', 'a1', '2026-11-21T02:00:00Z', 'x', 'x'),
                 (?, 's2', 'a2', '2026-11-20T06:00:00Z', 'x', 'x')
        "#,
    )
    .bind(tenant)
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("seed source states");

    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply local pricing migration");

    // --- local_model_pricing ---
    let gpt4o = get_local_model_pricing_sqlx(&pool, tenant, "gpt-4o")
        .await
        .expect("load gpt-4o")
        .expect("gpt-4o migrated");
    assert!(gpt4o.price_locked);
    assert_eq!(gpt4o.provider, "openai");
    assert_eq!(gpt4o.override_currency.as_deref(), Some("CNY"));
    assert_eq!(gpt4o.override_input_per_million, Some(10.0));
    assert_eq!(gpt4o.override_cache_read_per_million, Some(1.0));
    assert_eq!(gpt4o.override_cache_write_per_million, Some(12.0));
    assert_eq!(gpt4o.override_reasoning_per_million, Some(5.0));
    assert_eq!(gpt4o.override_output_per_million, Some(30.0));
    assert_eq!(gpt4o.ref_source_channel.as_deref(), Some("litellm"));
    assert_eq!(gpt4o.ref_raw_currency.as_deref(), Some("CNY"));
    assert_eq!(gpt4o.ref_raw_input_per_million, Some(20.0));
    assert_eq!(gpt4o.ref_raw_cache_read_per_million, Some(2.0));
    assert_eq!(gpt4o.ref_raw_output_per_million, Some(60.0));

    let claude = get_local_model_pricing_sqlx(&pool, tenant, "claude-3-7-sonnet")
        .await
        .expect("load claude")
        .expect("claude migrated");
    assert!(!claude.price_locked);
    assert_eq!(claude.ref_raw_currency.as_deref(), Some("CNY"));
    assert_eq!(claude.ref_raw_input_per_million, Some(21.75));
    assert_eq!(claude.ref_raw_cache_read_per_million, Some(2.175));
    assert_eq!(claude.ref_raw_cache_write_per_million, Some(27.1875));
    assert_eq!(claude.ref_raw_reasoning_per_million, Some(108.75));
    assert_eq!(claude.ref_raw_output_per_million, Some(108.75));
    assert_eq!(claude.override_input_per_million, None);

    let gemini = get_local_model_pricing_sqlx(&pool, tenant, "gemini-2.5-pro")
        .await
        .expect("load gemini")
        .expect("gemini migrated");
    assert!(!gemini.price_locked);
    assert_eq!(gemini.ref_raw_currency.as_deref(), Some("USD"));
    assert_eq!(gemini.ref_raw_input_per_million, Some(2.0));
    assert_eq!(gemini.ref_raw_output_per_million, Some(8.0));
    assert_eq!(gemini.override_input_per_million, None);

    assert!(
        get_local_model_pricing_sqlx(&pool, tenant, "unused-model")
            .await
            .expect("load unused")
            .is_none(),
        "unreferenced reference rows must not be migrated"
    );
    assert!(
        get_local_model_pricing_sqlx(&pool, tenant, "__ignore__::0123456789abcdef")
            .await
            .expect("load ignore")
            .is_none(),
        "ignore rows must never create pricing rows"
    );

    // --- local_model_bindings ---
    let bindings = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load bindings");
    let private = bindings
        .iter()
        .find(|b| b.raw_model_norm == "private-model")
        .expect("ignore binding for private-model");
    assert_eq!(private.action, LocalBindingAction::Ignore);
    assert_eq!(private.target_base_model_id, None);
    let rebind = bindings
        .iter()
        .find(|b| b.raw_model_norm == "gpt-4o-mini-2024-08-06")
        .expect("rebind binding");
    assert_eq!(rebind.action, LocalBindingAction::Rebind);
    assert_eq!(
        rebind.target_base_model_id.as_deref(),
        Some("claude-3-7-sonnet")
    );

    // --- conversation_usage_daily ---
    let daily =
        load_usage_daily_rows_sqlx(&pool, tenant, "2026-11-01", "2026-11-30", None, None, None)
            .await
            .expect("load daily rows");
    assert_eq!(daily.len(), 3, "daily rows: {daily:?}");
    let gpt_day = daily
        .iter()
        .find(|r| r.model == "gpt-4o")
        .expect("gpt-4o bucket");
    assert_eq!(gpt_day.usage_date, "2026-11-20");
    assert_eq!(gpt_day.source_id, "s1");
    assert_eq!(gpt_day.project_path, "/repo/a");
    assert_eq!(gpt_day.requests_count, 2);
    assert_eq!(gpt_day.input_tokens, 300);
    assert_eq!(gpt_day.cache_read_tokens, 10);
    assert_eq!(gpt_day.cache_write_tokens, 5);
    assert_eq!(gpt_day.reasoning_tokens, 2);
    assert_eq!(gpt_day.output_tokens, 120);
    assert_eq!(gpt_day.host_reported_cost, Some(0.5));
    assert_eq!(gpt_day.host_reported_currency.as_deref(), Some("USD"));
    assert_eq!(gpt_day.adapter_id, "a1");

    let unattributed = daily
        .iter()
        .find(|r| r.source_id == "s2")
        .expect("unattributed bucket");
    assert_eq!(unattributed.project_path, "");
    assert_eq!(unattributed.requests_count, 1);
    assert_eq!(unattributed.host_reported_cost, Some(1.0));

    // --- metadata carried over; legacy tables still present before the drop migration ---
    let scan_at = get_pricing_metadata_sqlx(&pool, tenant, "last_usage_scan_at")
        .await
        .expect("load metadata")
        .expect("scan timestamp migrated");
    assert_eq!(scan_at, "2026-11-21T02:00:00Z");

    for legacy in LEGACY_TABLES {
        assert!(
            table_exists(&pool, legacy).await,
            "{legacy} must still exist after the backfill"
        );
    }

    // --- idempotency: re-running the backfill must not duplicate or mutate counts ---
    let pricing_before = load_local_model_pricing_sqlx(&pool, tenant)
        .await
        .expect("load pricing");
    let bindings_before = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load bindings");
    let daily_before =
        load_usage_daily_rows_sqlx(&pool, tenant, "2026-11-01", "2026-11-30", None, None, None)
            .await
            .expect("load daily");

    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("re-apply local pricing migration");

    let pricing_after = load_local_model_pricing_sqlx(&pool, tenant)
        .await
        .expect("load pricing");
    let bindings_after = load_local_model_bindings_sqlx(&pool, tenant)
        .await
        .expect("load bindings");
    let daily_after =
        load_usage_daily_rows_sqlx(&pool, tenant, "2026-11-01", "2026-11-30", None, None, None)
            .await
            .expect("load daily");

    assert_eq!(pricing_before.len(), pricing_after.len());
    assert_eq!(bindings_before.len(), bindings_after.len());
    assert_eq!(daily_before.len(), daily_after.len());
    for after in &pricing_after {
        let before = pricing_before
            .iter()
            .find(|row| row.base_model_id == after.base_model_id)
            .expect("pricing row kept");
        assert_eq!(
            before.ref_raw_input_per_million,
            after.ref_raw_input_per_million
        );
        assert_eq!(
            before.override_input_per_million,
            after.override_input_per_million
        );
        assert_eq!(before.price_locked, after.price_locked);
    }
    for after in &daily_after {
        let before = daily_before
            .iter()
            .find(|row| {
                row.source_id == after.source_id
                    && row.usage_date == after.usage_date
                    && row.model == after.model
            })
            .expect("daily row kept");
        assert_eq!(before.requests_count, after.requests_count);
        assert_eq!(before.input_tokens, after.input_tokens);
        assert_eq!(before.host_reported_cost, after.host_reported_cost);
    }

    // --- contract rehearsal: the production drop script retires the legacy shape ---
    sqlx::raw_sql(DROP_LEGACY_PRICING_USAGE_TABLES_SQL)
        .execute(&pool)
        .await
        .expect("apply drop migration");

    for legacy in LEGACY_TABLES {
        assert!(
            !table_exists(&pool, legacy).await,
            "{legacy} must be gone after the drop migration"
        );
    }
    for legacy_index in LEGACY_INDEXES {
        assert!(
            !index_exists(&pool, legacy_index).await,
            "{legacy_index} must be gone after the drop migration"
        );
    }

    // The converged tables keep every migrated row after the legacy tables disappear.
    assert_eq!(
        load_local_model_pricing_sqlx(&pool, tenant)
            .await
            .expect("load pricing after drop")
            .len(),
        pricing_after.len(),
        "dropping legacy tables must not touch local_model_pricing"
    );
    assert_eq!(
        load_local_model_bindings_sqlx(&pool, tenant)
            .await
            .expect("load bindings after drop")
            .len(),
        bindings_after.len(),
        "dropping legacy tables must not touch local_model_bindings"
    );
    assert_eq!(
        load_usage_daily_rows_sqlx(&pool, tenant, "2026-11-01", "2026-11-30", None, None, None)
            .await
            .expect("load daily after drop")
            .len(),
        daily_after.len(),
        "dropping legacy tables must not touch conversation_usage_daily"
    );
    let gpt_after_drop = get_local_model_pricing_sqlx(&pool, tenant, "gpt-4o")
        .await
        .expect("load gpt-4o after drop")
        .expect("gpt-4o still priced");
    assert!(gpt_after_drop.price_locked);
    assert_eq!(gpt_after_drop.override_input_per_million, Some(10.0));

    // --- the drop script must be idempotent when re-run ---
    for attempt in 0..2 {
        sqlx::raw_sql(DROP_LEGACY_PRICING_USAGE_TABLES_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| {
                panic!("re-run drop migration #{attempt} must succeed: {error}")
            });
    }
    assert_eq!(
        load_local_model_pricing_sqlx(&pool, tenant)
            .await
            .expect("load pricing after re-run")
            .len(),
        pricing_after.len()
    );
}

const LEGACY_TABLES: [&str; 3] = [
    "model_pricing_catalog",
    "conversation_usage_events",
    "conversation_usage_source_states",
];

const LEGACY_INDEXES: [&str; 8] = [
    "idx_pricing_catalog_lookup",
    "idx_pricing_catalog_provider",
    "idx_usage_events_tenant_time",
    "idx_usage_events_source_time",
    "idx_usage_events_model_time",
    "idx_usage_events_adapter_time",
    "idx_usage_events_observation",
    "idx_conversation_usage_events_tenant_session_turn",
];

async fn index_exists(pool: &SqlitePool, name: &str) -> bool {
    sqlx::query("SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await
        .expect("query sqlite_master for index")
        .is_some()
}

/// A freshly migrated database must already be at the converged shape: none of the legacy
/// tables exist, and the new pricing/usage tables plus the metadata KV survive.
#[tokio::test(flavor = "multi_thread")]
async fn full_migration_chain_retires_legacy_tables() {
    let pool = create_test_pool().await;

    for legacy in LEGACY_TABLES {
        assert!(
            !table_exists(&pool, legacy).await,
            "{legacy} must not exist in a freshly migrated database"
        );
    }
    for legacy_index in LEGACY_INDEXES {
        assert!(
            !index_exists(&pool, legacy_index).await,
            "{legacy_index} must not exist in a freshly migrated database"
        );
    }
    for converged in [
        "local_model_pricing",
        "local_model_bindings",
        "conversation_usage_daily",
        "model_pricing_metadata",
    ] {
        assert!(
            table_exists(&pool, converged).await,
            "{converged} must remain in the converged schema"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn migration_succeeds_on_empty_and_metadata_only_database() {
    let pool = create_pre_convergence_pool().await;

    // Empty database: run twice.
    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply on empty db");
    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply again on empty db");

    // Metadata-only database.
    set_pricing_metadata_sqlx(&pool, "t2", "usd_to_cny_rate", "7.1")
        .await
        .expect("seed metadata");
    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply on metadata-only db");

    let rate = get_pricing_metadata_sqlx(&pool, "t2", "usd_to_cny_rate")
        .await
        .expect("read metadata");
    assert_eq!(rate.as_deref(), Some("7.1"));
    assert!(load_local_model_pricing_sqlx(&pool, "t2")
        .await
        .expect("load pricing")
        .is_empty());
    assert!(load_local_model_bindings_sqlx(&pool, "t2")
        .await
        .expect("load bindings")
        .is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ref_and_override_prices_never_overwrite_each_other() {
    let pool = create_test_pool().await;
    let tenant = "t3";
    let base = "gpt-4o";

    upsert_local_ref_price_sqlx(
        &pool,
        tenant,
        base,
        &LocalReferencePrice {
            provider: "openai".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(2.5),
            cache_read_per_million: Some(0.25),
            cache_write_per_million: Some(3.0),
            reasoning_per_million: Some(10.0),
            output_per_million: Some(10.0),
            synced_at: Some("2026-11-01T00:00:00Z".to_string()),
        },
    )
    .await
    .expect("upsert ref");

    let row = get_local_model_pricing_sqlx(&pool, tenant, base)
        .await
        .expect("load")
        .expect("row");
    assert!(!row.price_locked);
    assert_eq!(row.ref_raw_input_per_million, Some(2.5));
    assert_eq!(row.override_input_per_million, None);

    upsert_local_override_price_sqlx(
        &pool,
        tenant,
        base,
        &LocalOverridePrice {
            currency: "CNY".to_string(),
            input_per_million: 18.0,
            cache_read_per_million: 1.8,
            cache_write_per_million: 21.6,
            reasoning_per_million: 72.0,
            output_per_million: 72.0,
        },
    )
    .await
    .expect("upsert override");

    upsert_local_ref_price_sqlx(
        &pool,
        tenant,
        base,
        &LocalReferencePrice {
            provider: "openai".to_string(),
            source_channel: Some("openrouter".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(3.0),
            output_per_million: Some(12.0),
            synced_at: Some("2026-11-02T00:00:00Z".to_string()),
            ..Default::default()
        },
    )
    .await
    .expect("refresh ref");

    let row = get_local_model_pricing_sqlx(&pool, tenant, base)
        .await
        .expect("load")
        .expect("row");
    assert!(row.price_locked, "ref refresh must not unlock");
    assert_eq!(row.ref_raw_input_per_million, Some(3.0));
    assert_eq!(row.ref_source_channel.as_deref(), Some("openrouter"));
    assert_eq!(
        row.override_input_per_million,
        Some(18.0),
        "ref refresh must not overwrite override"
    );
    assert_eq!(row.override_output_per_million, Some(72.0));

    assert!(
        set_local_model_price_locked_sqlx(&pool, tenant, base, false)
            .await
            .expect("unlock")
    );
    let unlocked = get_local_model_pricing_sqlx(&pool, tenant, base)
        .await
        .expect("load")
        .expect("row");
    assert!(!unlocked.price_locked);
    assert_eq!(
        unlocked.ref_raw_input_per_million,
        Some(3.0),
        "unlock must keep the reference snapshot"
    );

    assert!(clear_local_override_price_sqlx(&pool, tenant, base)
        .await
        .expect("clear override"));
    let cleared = get_local_model_pricing_sqlx(&pool, tenant, base)
        .await
        .expect("load")
        .expect("row");
    assert_eq!(cleared.override_input_per_million, None);
    assert_eq!(cleared.override_currency, None);
    assert_eq!(cleared.ref_raw_input_per_million, Some(3.0));

    let used = list_local_used_model_names_sqlx(&pool, tenant)
        .await
        .expect("list used");
    assert_eq!(used, vec![base.to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn override_upsert_keeps_existing_ref_snapshot() {
    let pool = create_test_pool().await;
    let tenant = "t4";
    let base = "claude-3-7-sonnet";

    upsert_local_override_price_sqlx(
        &pool,
        tenant,
        base,
        &LocalOverridePrice {
            currency: "CNY".to_string(),
            input_per_million: 0.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 0.0,
        },
    )
    .await
    .expect("lock free price");

    let locked = get_local_model_pricing_sqlx(&pool, tenant, base)
        .await
        .expect("load")
        .expect("row");
    assert!(locked.price_locked);
    assert_eq!(locked.ref_raw_input_per_million, None);

    upsert_local_ref_price_sqlx(
        &pool,
        tenant,
        base,
        &LocalReferencePrice {
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(3.0),
            output_per_million: Some(15.0),
            ..Default::default()
        },
    )
    .await
    .expect("sync ref");

    let synced = get_local_model_pricing_sqlx(&pool, tenant, base)
        .await
        .expect("load")
        .expect("row");
    assert!(synced.price_locked, "sync must not unlock a free price");
    assert_eq!(synced.override_input_per_million, Some(0.0));
    assert_eq!(synced.ref_raw_input_per_million, Some(3.0));
}
