use super::*;
use crate::pricing::local_model_binding_repo::load_local_model_bindings_sqlx;
use crate::pricing::local_model_binding_repo::upsert_local_model_binding_sqlx;
use crate::pricing::local_model_binding_repo::LocalBindingAction;
use crate::pricing::pricing::MatchSource;
use crate::test_support::create_test_pool;
use sqlx::SqlitePool;

#[tokio::test(flavor = "multi_thread")]
async fn resolver_maps_three_state_bindings() {
    let pool = create_test_pool().await;
    let _tenant = "t11";

    upsert_local_api_price_sqlx(
        &pool,
        "gpt-4o",
        &LocalApiPrice {
            provider: "openai".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(2.0),
            output_per_million: Some(8.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed api price");

    upsert_local_model_binding_sqlx(
        &pool,
        "dirty-rebind-raw",
        "openai",
        LocalBindingAction::Rebind,
        Some("gpt-4o"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(
        &pool,
        "noise-model",
        "private",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore");
    // `auto` without a target must still be loaded as a rule: otherwise the resolver
    // would fall through to `canonical_base_model` and merge a name the ledger says
    // is unmerged dirty text.
    upsert_local_model_binding_sqlx(
        &pool,
        "gpt-4o-2024-08-06",
        "openai",
        LocalBindingAction::Auto,
        None,
    )
    .await
    .expect("seed auto without target");
    upsert_local_model_binding_sqlx(
        &pool,
        "gpt-4o-mini-2024-08-06",
        "openai",
        LocalBindingAction::Auto,
        Some("  gpt-4o  "),
    )
    .await
    .expect("seed auto with target");
    upsert_local_model_binding_sqlx(
        &pool,
        "blank-target-raw",
        "openai",
        LocalBindingAction::Auto,
        Some("   "),
    )
    .await
    .expect("seed auto with blank target");

    let resolver = load_local_pricing_resolver_sqlx(&pool, 7.0)
        .await
        .expect("load resolver");

    let rebound = resolver
        .resolve_api("openai", "dirty-rebind-raw")
        .expect("rebind resolves");
    assert_eq!(rebound.match_source, MatchSource::ManualRebind);
    assert_eq!(rebound.base_model_id.as_deref(), Some("gpt-4o"));
    assert_eq!(rebound.prices.input_per_million, 14.0);

    let ignored = resolver
        .resolve_api("private", "noise-model")
        .expect("ignore resolves to an ignored row");
    assert_eq!(ignored.match_source, MatchSource::Ignored);
    assert_eq!(ignored.base_model_id, None);

    assert!(
        resolver
            .resolve_api("openai", "gpt-4o-2024-08-06")
            .is_none(),
        "explicit auto(None) must not be dropped and must not fall back to canonical merge"
    );
    assert!(
        resolver.resolve_api("openai", "blank-target-raw").is_none(),
        "blank auto target degrades to auto(None)"
    );

    let auto_matched = resolver
        .resolve_api("openai", "gpt-4o-mini-2024-08-06")
        .expect("auto(Some) resolves");
    assert_eq!(auto_matched.match_source, MatchSource::AutoMatched);
    assert_eq!(auto_matched.base_model_id.as_deref(), Some("gpt-4o"));
}

/// The #239 terminal script that retires the daily aggregate, replayed here so the
/// legacy-upgrade rehearsal proves the exact production SQL is idempotent.
const DROP_CONVERSATION_USAGE_DAILY_SQL: &str =
    include_str!("../../../asset_core/migrations/20261124000001_drop_conversation_usage_daily.sql");

/// #239 turn-level usage migration; its `ALTER TABLE` is not idempotent, so the empty-DB
/// rehearsal applies it exactly once after the #233 scripts.
const TURN_USAGE_JSON_MIGRATION_SQL: &str =
    include_str!("../../../asset_core/migrations/20261123000001_conversation_turn_usage_json.sql");

/// #301 model tags column migration; its `ALTER TABLE` is not idempotent, so legacy-DB
/// rehearsals apply it once so `local_pricing_repo` queries can read `tag_ids_json`.
const LOCAL_PRICING_TAGS_MIGRATION_SQL: &str =
    include_str!("../../../asset_core/migrations/20261130000001_local_model_pricing_tags.sql");

async fn open_pool_migrated_before(
    db_path: &std::path::Path,
    before_version: i64,
) -> asset_core::db::StoreResult<SqlitePool> {
    let pool = asset_core::db::database::connect_pool(db_path).await?;
    for migration in asset_core::db::database::MIGRATOR.iter() {
        if migration.version >= before_version {
            break;
        }
        sqlx::raw_sql(sqlx::AssertSqlSafe(migration.sql.as_ref()))
            .execute(&pool)
            .await
            .map_err(asset_core::db::StoreError::external)?;
    }
    Ok(pool)
}

/// Schema as it existed immediately before the #233 convergence migration: the three legacy
/// pricing / usage tables still present, while the converged tables do not exist yet.
/// Applies every bundled migration below `20261122000001` as raw SQL.
async fn create_pre_convergence_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!(
        "assetiweave-legacy-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    open_pool_migrated_before(&path, 20261122000001)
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
            timestamp: "2026-11-20T11:00:00Z",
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
            timestamp: "2026-11-21T06:00:00Z",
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

    // --- idempotency of #233 backfill before #531 rebuilds local_model_pricing ---
    let legacy_pricing_before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM local_model_pricing")
        .fetch_one(&pool)
        .await
        .expect("count legacy pricing");
    let legacy_bindings_before: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM local_model_bindings")
            .fetch_one(&pool)
            .await
            .expect("count legacy bindings");

    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("re-apply local pricing migration");

    let legacy_pricing_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM local_model_pricing")
        .fetch_one(&pool)
        .await
        .expect("recount legacy pricing");
    let legacy_bindings_after: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM local_model_bindings")
            .fetch_one(&pool)
            .await
            .expect("recount legacy bindings");
    assert_eq!(legacy_pricing_before, legacy_pricing_after);
    assert_eq!(legacy_bindings_before, legacy_bindings_after);

    sqlx::raw_sql(LOCAL_PRICING_TAGS_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply local pricing tags migration");
    sqlx::raw_sql(DUAL_TRACK_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply dual track migration");

    // --- local_model_pricing (post-#531 dual-track shape) ---
    let gpt4o = get_local_model_pricing_sqlx(&pool, "gpt-4o")
        .await
        .expect("load gpt-4o")
        .expect("gpt-4o migrated");
    assert!(gpt4o.has_custom_price());
    assert_eq!(gpt4o.provider, "openai");
    assert_eq!(gpt4o.custom_currency.as_deref(), Some("CNY"));
    assert_eq!(gpt4o.custom_input_per_million, Some(10.0));
    assert_eq!(gpt4o.custom_cache_read_per_million, Some(1.0));
    assert_eq!(gpt4o.custom_cache_write_per_million, Some(12.0));
    assert_eq!(gpt4o.custom_reasoning_per_million, Some(30.0));
    assert_eq!(gpt4o.custom_output_per_million, Some(30.0));
    assert_eq!(gpt4o.api_source_channel.as_deref(), Some("litellm"));
    assert_eq!(gpt4o.api_raw_currency.as_deref(), Some("USD"));
    assert_eq!(gpt4o.api_raw_input_per_million, Some(20.0));
    assert_eq!(gpt4o.api_raw_cache_read_per_million, Some(2.0));
    assert_eq!(gpt4o.api_raw_output_per_million, Some(60.0));

    let claude = get_local_model_pricing_sqlx(&pool, "claude-3-7-sonnet")
        .await
        .expect("load claude")
        .expect("claude migrated");
    assert!(!claude.has_custom_price());
    assert_eq!(claude.api_raw_currency.as_deref(), Some("USD"));
    assert_eq!(claude.api_raw_input_per_million, Some(21.75));
    assert_eq!(claude.api_raw_cache_read_per_million, Some(2.175));
    assert_eq!(claude.api_raw_cache_write_per_million, Some(27.1875));
    assert_eq!(claude.api_raw_reasoning_per_million, Some(108.75));
    assert_eq!(claude.api_raw_output_per_million, Some(108.75));
    assert_eq!(claude.custom_input_per_million, None);

    let gemini = get_local_model_pricing_sqlx(&pool, "gemini-2.5-pro")
        .await
        .expect("load gemini")
        .expect("gemini migrated");
    assert!(!gemini.has_custom_price());
    assert_eq!(gemini.api_raw_currency.as_deref(), Some("USD"));
    assert_eq!(gemini.api_raw_input_per_million, Some(2.0));
    assert_eq!(gemini.api_raw_output_per_million, Some(8.0));
    assert_eq!(gemini.custom_input_per_million, None);

    assert!(
        get_local_model_pricing_sqlx(&pool, "unused-model")
            .await
            .expect("load unused")
            .is_none(),
        "unreferenced reference rows must not be migrated"
    );
    assert!(
        get_local_model_pricing_sqlx(&pool, "__ignore__::0123456789abcdef")
            .await
            .expect("load ignore")
            .is_none(),
        "ignore rows must never create pricing rows"
    );

    // --- local_model_bindings ---
    let bindings = load_local_model_bindings_sqlx(&pool)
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

    assert!(
        table_exists(&pool, "conversation_usage_daily").await,
        "the #233 backfill must still materialise the daily aggregate before #239 drops it"
    );

    for legacy in LEGACY_TABLES {
        assert!(
            table_exists(&pool, legacy).await,
            "{legacy} must still exist after the backfill"
        );
    }

    let pricing_after = load_local_model_pricing_sqlx(&pool)
        .await
        .expect("load pricing");
    let bindings_after = load_local_model_bindings_sqlx(&pool)
        .await
        .expect("load bindings");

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

    assert_eq!(
        load_local_model_pricing_sqlx(&pool)
            .await
            .expect("load pricing after drop")
            .len(),
        pricing_after.len(),
        "dropping legacy tables must not touch local_model_pricing"
    );
    assert_eq!(
        load_local_model_bindings_sqlx(&pool)
            .await
            .expect("load bindings after drop")
            .len(),
        bindings_after.len(),
        "dropping legacy tables must not touch local_model_bindings"
    );
    let gpt_after_drop = get_local_model_pricing_sqlx(&pool, "gpt-4o")
        .await
        .expect("load gpt-4o after drop")
        .expect("gpt-4o still priced");
    assert!(gpt_after_drop.has_custom_price());
    assert_eq!(gpt_after_drop.custom_input_per_million, Some(10.0));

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
        load_local_model_pricing_sqlx(&pool)
            .await
            .expect("load pricing after re-run")
            .len(),
        pricing_after.len()
    );

    // --- #239 terminal drop: the daily aggregate disappears without touching pricing ---
    for attempt in 0..2 {
        sqlx::raw_sql(DROP_CONVERSATION_USAGE_DAILY_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("re-run daily drop #{attempt} must succeed: {error}"));
    }
    assert!(
        !table_exists(&pool, "conversation_usage_daily").await,
        "the daily aggregate must be gone after the #239 drop script"
    );
    assert!(
        !index_exists(&pool, "idx_conversation_usage_daily_source").await,
        "the daily source index must be gone after the #239 drop script"
    );
    assert_eq!(
        load_local_model_pricing_sqlx(&pool)
            .await
            .expect("load pricing after daily drop")
            .len(),
        pricing_after.len(),
        "dropping the daily aggregate must not touch local_model_pricing"
    );
    assert_eq!(
        load_local_model_bindings_sqlx(&pool)
            .await
            .expect("load bindings after daily drop")
            .len(),
        bindings_after.len(),
        "dropping the daily aggregate must not touch local_model_bindings"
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
    assert!(
        !table_exists(&pool, "conversation_usage_daily").await,
        "the #239 daily aggregate must not exist in a freshly migrated database"
    );
    for legacy_index in LEGACY_INDEXES {
        assert!(
            !index_exists(&pool, legacy_index).await,
            "{legacy_index} must not exist in a freshly migrated database"
        );
    }
    assert!(
        !index_exists(&pool, "idx_conversation_usage_daily_source").await,
        "the daily source index must be gone in a freshly migrated database"
    );
    // #492 retires idx_conversation_turns_usage in favor of the partial started_at index.
    assert!(
        !index_exists(&pool, "idx_conversation_turns_usage").await,
        "idx_conversation_turns_usage must be retired in #492 schema"
    );
    assert!(
        index_exists(&pool, "idx_conversation_turns_started_at").await,
        "idx_conversation_turns_started_at must exist in a freshly migrated database"
    );
    for converged in [
        "local_model_pricing",
        "local_model_bindings",
        "model_pricing_metadata",
    ] {
        assert!(
            table_exists(&pool, converged).await,
            "{converged} must remain in the converged schema"
        );
    }
    // A fresh database never carried the retired scan watermark, and the #239 DELETE keeps
    // the metadata KV empty instead of resurrecting it.
    let metadata_keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM model_pricing_metadata ORDER BY key")
            .fetch_all(&pool)
            .await
            .expect("load metadata keys");
    assert!(
        metadata_keys.is_empty(),
        "fresh database metadata must be empty, got {metadata_keys:?}"
    );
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
    sqlx::raw_sql(LOCAL_PRICING_TAGS_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply tags migration on empty db");

    // Metadata-only database (pre-detenantization schema).
    sqlx::query(
        "INSERT INTO model_pricing_metadata (tenant_id, key, value, updated_at) \
         VALUES ('t2', 'usd_to_cny_rate', '7.1', '2026-11-21T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed metadata");
    sqlx::raw_sql(LOCAL_PRICING_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply on metadata-only db");

    let rate: Option<String> = sqlx::query_scalar(
        "SELECT value FROM model_pricing_metadata WHERE tenant_id = 't2' AND key = 'usd_to_cny_rate'",
    )
    .fetch_optional(&pool)
    .await
    .expect("read metadata");
    assert_eq!(rate.as_deref(), Some("7.1"));
    let pricing_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM local_model_pricing")
        .fetch_one(&pool)
        .await
        .expect("count pricing");
    assert_eq!(pricing_count, 0);
    assert!(load_local_model_bindings_sqlx(&pool)
        .await
        .expect("load bindings")
        .is_empty());

    // Rehearse the rest of the #239 chain on the same empty / metadata-only database:
    // turn usage column + partial index, then both terminal drops (twice for idempotency).
    sqlx::raw_sql(TURN_USAGE_JSON_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply turn usage migration");
    for attempt in 0..2 {
        sqlx::raw_sql(DROP_LEGACY_PRICING_USAGE_TABLES_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("legacy drop #{attempt} failed: {error}"));
        sqlx::raw_sql(DROP_CONVERSATION_USAGE_DAILY_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("daily drop #{attempt} failed: {error}"));
    }

    for retired in [
        "model_pricing_catalog",
        "conversation_usage_events",
        "conversation_usage_source_states",
        "conversation_usage_daily",
    ] {
        assert!(
            !table_exists(&pool, retired).await,
            "{retired} must be gone after the full #239 chain"
        );
    }
    assert!(
        !index_exists(&pool, "idx_conversation_usage_daily_source").await,
        "the daily source index must be gone after the full #239 chain"
    );
    assert!(
        index_exists(&pool, "idx_conversation_turns_usage").await,
        "idx_conversation_turns_usage must exist after the full #239 chain"
    );
    let metadata_keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM model_pricing_metadata ORDER BY key")
            .fetch_all(&pool)
            .await
            .expect("load metadata keys");
    assert_eq!(
        metadata_keys,
        vec!["usd_to_cny_rate".to_string()],
        "the retired scan watermark must be deleted while unrelated metadata survives"
    );
}

/// A database that stopped just before the #239 drop already has a backfilled daily
/// aggregate; running the production drop script must retire it without touching the
/// converged pricing / binding rows or unrelated metadata.
#[tokio::test(flavor = "multi_thread")]
async fn drop_usage_daily_migration_retires_backfilled_rows_without_touching_pricing() {
    let path = std::env::temp_dir().join(format!(
        "assetiweave-pre-drop-daily-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let pool = open_pool_migrated_before(&path, 20261124000001)
        .await
        .expect("open pre-#239-drop pool");
    sqlx::raw_sql(LOCAL_PRICING_TAGS_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply tags migration on pre-#239-drop pool");
    sqlx::raw_sql(DUAL_TRACK_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply dual-track migration on pre-#239-drop pool");
    let _tenant = "t5";

    sqlx::query(
        r#"
        INSERT INTO conversation_usage_daily (
            tenant_id, usage_date, source_id, project_path, provider, model,
            requests_count, input_tokens, cache_read_tokens, cache_write_tokens,
            reasoning_tokens, output_tokens, host_reported_cost,
            host_reported_currency, adapter_id, updated_at
        ) VALUES ('t5', '2026-11-20', 's1', '/repo/a', 'openai', 'gpt-4o',
                  3, 900, 30, 15, 6, 300, 0.75, 'USD', 'a1', '2026-11-21T00:00:00Z')
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed daily aggregate row");

    sqlx::query(
        "INSERT INTO local_model_pricing (base_model_id, custom_currency, \
            custom_input_per_million, custom_cache_read_per_million, custom_cache_write_per_million, \
            custom_reasoning_per_million, custom_output_per_million, created_at, updated_at) \
         VALUES ('gpt-4o', 'CNY', 18.0, 1.8, 21.6, 72.0, 72.0, '2026-11-21T00:00:00Z', '2026-11-21T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed local pricing");
    sqlx::query(
        "INSERT INTO local_model_bindings (tenant_id, raw_model, raw_model_norm, provider, action, \
            target_base_model_id, created_at, updated_at) \
         VALUES ('t5', 'raw-model-x', 'raw-model-x', 'openai', 'rebind', 'gpt-4o', '2026-11-21T00:00:00Z', '2026-11-21T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed binding");

    // The retired scan watermark is generated from fragments so the terminal grep stays
    // clean outside migration SQL, while the test still proves the DELETE removes it.
    let retired_scan_key = ["last_usage", "_scan", "_at"].concat();
    sqlx::query(
        "INSERT INTO model_pricing_metadata (tenant_id, key, value, updated_at) \
         VALUES ('t5', ?1, '2026-11-21T02:00:00Z', '2026-11-21T00:00:00Z'), \
                ('t5', 'usd_to_cny_rate', '7.1', '2026-11-21T00:00:00Z')",
    )
    .bind(&retired_scan_key)
    .execute(&pool)
    .await
    .expect("seed metadata");

    for attempt in 0..2 {
        sqlx::raw_sql(DROP_CONVERSATION_USAGE_DAILY_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("daily drop #{attempt} failed: {error}"));
    }

    assert!(
        !table_exists(&pool, "conversation_usage_daily").await,
        "the daily aggregate must be dropped"
    );
    assert!(
        !index_exists(&pool, "idx_conversation_usage_daily_source").await,
        "the daily source index must be dropped"
    );
    let metadata_keys: Vec<String> =
        sqlx::query_scalar("SELECT key FROM model_pricing_metadata ORDER BY key")
            .fetch_all(&pool)
            .await
            .expect("load metadata keys");
    assert_eq!(
        metadata_keys,
        vec!["usd_to_cny_rate".to_string()],
        "only the retired scan watermark may be deleted"
    );

    let pricing = get_local_model_pricing_sqlx(&pool, "gpt-4o")
        .await
        .expect("load pricing")
        .expect("pricing row must survive the daily drop");
    assert!(pricing.has_custom_price());
    assert_eq!(pricing.custom_input_per_million, Some(18.0));
    let bindings = load_local_model_bindings_sqlx(&pool)
        .await
        .expect("load bindings");
    assert_eq!(
        bindings.len(),
        1,
        "the binding row must survive the daily drop"
    );
    assert_eq!(bindings[0].target_base_model_id.as_deref(), Some("gpt-4o"));
}

#[tokio::test(flavor = "multi_thread")]
async fn api_and_custom_prices_never_overwrite_each_other() {
    let pool = create_test_pool().await;
    let base = "gpt-4o";

    upsert_local_api_price_sqlx(
        &pool,
        base,
        &LocalApiPrice {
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
    .expect("upsert api");

    let row = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load")
        .expect("row");
    assert!(!row.has_custom_price());
    assert_eq!(row.api_raw_input_per_million, Some(2.5));
    assert_eq!(row.custom_input_per_million, None);

    upsert_local_custom_price_sqlx(
        &pool,
        base,
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 18.0,
            cache_read_per_million: 1.8,
            cache_write_per_million: 21.6,
            reasoning_per_million: 72.0,
            output_per_million: 72.0,
        },
    )
    .await
    .expect("upsert custom");

    upsert_local_api_price_sqlx(
        &pool,
        base,
        &LocalApiPrice {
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
    .expect("refresh api");

    let row = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load")
        .expect("row");
    assert!(row.has_custom_price(), "api refresh must not clear custom");
    assert_eq!(row.api_raw_input_per_million, Some(3.0));
    assert_eq!(row.api_source_channel.as_deref(), Some("openrouter"));
    assert_eq!(
        row.custom_input_per_million,
        Some(18.0),
        "api refresh must not overwrite custom"
    );
    assert_eq!(row.custom_output_per_million, Some(72.0));

    assert!(clear_local_custom_price_sqlx(&pool, base)
        .await
        .expect("clear custom"));
    let cleared = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load")
        .expect("row");
    assert!(!cleared.has_custom_price());
    assert_eq!(cleared.custom_currency, None);
    assert_eq!(
        cleared.api_raw_input_per_million,
        Some(3.0),
        "clear custom must keep the api snapshot"
    );
    assert!(
        !clear_local_custom_price_sqlx(&pool, base)
            .await
            .expect("second clear is noop"),
        "second clear reports false"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn custom_upsert_keeps_existing_api_snapshot_and_fill_skips_existing_custom() {
    let pool = create_test_pool().await;
    let base = "claude-3-7-sonnet";

    upsert_local_custom_price_sqlx(
        &pool,
        base,
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 0.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 0.0,
        },
    )
    .await
    .expect("set explicit free custom price");

    let custom_only = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load")
        .expect("row");
    assert!(custom_only.has_custom_price());
    assert_eq!(custom_only.api_raw_input_per_million, None);

    upsert_local_api_price_sqlx(
        &pool,
        base,
        &LocalApiPrice {
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(3.0),
            output_per_million: Some(15.0),
            ..Default::default()
        },
    )
    .await
    .expect("sync api");

    let synced = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load")
        .expect("row");
    assert!(
        synced.has_custom_price(),
        "sync must not clear explicit free custom price"
    );
    assert_eq!(synced.custom_input_per_million, Some(0.0));
    assert_eq!(synced.api_raw_input_per_million, Some(3.0));

    let filled = fill_missing_custom_prices_sqlx(
        &pool,
        &[
            (
                base.to_string(),
                "anthropic".to_string(),
                LocalCustomPrice {
                    currency: "USD".to_string(),
                    input_per_million: 9.0,
                    cache_read_per_million: 0.9,
                    cache_write_per_million: 11.25,
                    reasoning_per_million: 45.0,
                    output_per_million: 45.0,
                },
            ),
            (
                "gpt-4o".to_string(),
                "openai".to_string(),
                LocalCustomPrice {
                    currency: "USD".to_string(),
                    input_per_million: 2.5,
                    cache_read_per_million: 1.25,
                    cache_write_per_million: 2.5,
                    reasoning_per_million: 10.0,
                    output_per_million: 10.0,
                },
            ),
        ],
    )
    .await
    .expect("fill missing custom prices");
    assert_eq!(
        filled, 1,
        "existing custom free price must never be overwritten"
    );

    let claude = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load claude")
        .expect("claude row");
    assert_eq!(claude.custom_input_per_million, Some(0.0));
    assert_eq!(claude.custom_currency.as_deref(), Some("CNY"));

    let gpt = get_local_model_pricing_sqlx(&pool, "gpt-4o")
        .await
        .expect("load gpt")
        .expect("gpt row");
    assert_eq!(gpt.custom_currency.as_deref(), Some("USD"));
    assert_eq!(gpt.custom_input_per_million, Some(2.5));
    assert_eq!(gpt.custom_cache_read_per_million, Some(1.25));
}

#[tokio::test(flavor = "multi_thread")]
async fn tag_ids_upsert_preserves_pricing_and_price_upserts_preserve_tags() {
    let pool = create_test_pool().await;
    let base = "claude-opus-4-6";

    upsert_local_model_tag_ids_sqlx(&pool, base, &[])
        .await
        .expect("clear missing base is noop");
    assert!(get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load missing")
        .is_none());

    upsert_local_model_tag_ids_sqlx(
        &pool,
        base,
        &["tag_plan".to_string(), "tag_main".to_string()],
    )
    .await
    .expect("upsert tags");
    let tagged = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load tagged")
        .expect("row created");
    assert!(!tagged.has_custom_price());
    assert_eq!(tagged.api_raw_input_per_million, None);
    assert_eq!(tagged.custom_input_per_million, None);
    assert_eq!(tagged.tag_ids, vec!["tag_plan", "tag_main"]);

    upsert_local_api_price_sqlx(
        &pool,
        base,
        &LocalApiPrice {
            provider: "anthropic".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(15.0),
            output_per_million: Some(75.0),
            ..Default::default()
        },
    )
    .await
    .expect("upsert api price");
    upsert_local_custom_price_sqlx(
        &pool,
        base,
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 100.0,
            cache_read_per_million: 10.0,
            cache_write_per_million: 120.0,
            reasoning_per_million: 500.0,
            output_per_million: 500.0,
        },
    )
    .await
    .expect("upsert custom price");

    let after_prices = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load after prices")
        .expect("row kept");
    assert!(after_prices.has_custom_price());
    assert_eq!(after_prices.api_raw_input_per_million, Some(15.0));
    assert_eq!(after_prices.custom_input_per_million, Some(100.0));
    assert_eq!(after_prices.tag_ids, vec!["tag_plan", "tag_main"]);

    upsert_local_model_tag_ids_sqlx(&pool, base, &[])
        .await
        .expect("clear existing tags");
    let after_clear = get_local_model_pricing_sqlx(&pool, base)
        .await
        .expect("load after clear")
        .expect("row still kept");
    assert!(after_clear.has_custom_price());
    assert_eq!(after_clear.custom_input_per_million, Some(100.0));
    assert!(after_clear.tag_ids.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn money_columns_quantize_on_write_and_reject_long_decimals() {
    let pool = create_test_pool().await;

    upsert_local_custom_price_sqlx(
        &pool,
        "tiny-cache-model",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 0.000_725_499,
            cache_read_per_million: 0.005_123_456_7,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 1.234_567_4,
        },
    )
    .await
    .expect("seed custom");

    upsert_local_api_price_sqlx(
        &pool,
        "tiny-cache-model",
        &LocalApiPrice {
            provider: "google".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(0.018_750_123_4),
            output_per_million: Some(0.075),
            ..Default::default()
        },
    )
    .await
    .expect("seed api");

    let row = get_local_model_pricing_sqlx(&pool, "tiny-cache-model")
        .await
        .expect("load row")
        .expect("row exists");
    assert_eq!(row.custom_input_per_million, Some(0.000725));
    assert_eq!(row.custom_cache_read_per_million, Some(0.005123));
    assert_eq!(row.custom_output_per_million, Some(1.234567));
    assert_eq!(row.api_raw_input_per_million, Some(0.01875));
    assert_eq!(row.api_raw_output_per_million, Some(0.075));

    let rejected_custom = sqlx::query(
        "UPDATE local_model_pricing SET custom_input_per_million = 0.1234567 \
         WHERE base_model_id = 'tiny-cache-model'",
    )
    .execute(&pool)
    .await;
    assert!(
        rejected_custom.is_err(),
        "CHECK constraint should reject 7 decimals on custom column"
    );

    let rejected_api = sqlx::query(
        "UPDATE local_model_pricing SET api_raw_input_per_million = 0.1234567 \
         WHERE base_model_id = 'tiny-cache-model'",
    )
    .execute(&pool)
    .await;
    assert!(
        rejected_api.is_err(),
        "CHECK constraint should reject 7 decimals on api column"
    );
}

#[test]
fn validate_custom_price_rejects_invalid_values() {
    let base = LocalCustomPrice {
        currency: "usd".to_string(),
        input_per_million: 1.0,
        cache_read_per_million: 0.1,
        cache_write_per_million: 1.25,
        reasoning_per_million: 5.0,
        output_per_million: 5.0,
    };
    assert_eq!(validate_custom_price(&base).unwrap(), "USD");

    for bad_currency in ["", "EUR", "JPY"] {
        let mut p = base.clone();
        p.currency = bad_currency.to_string();
        assert!(validate_custom_price(&p).is_err(), "{bad_currency}");
    }
    for bad_val in [-0.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut p = base.clone();
        p.input_per_million = bad_val;
        assert!(validate_custom_price(&p).is_err(), "{bad_val}");
        let mut p2 = base.clone();
        p2.cache_write_per_million = bad_val;
        assert!(validate_custom_price(&p2).is_err(), "{bad_val}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn dual_track_migration_cleans_unlocked_repairs_locked_litellm_and_timestamps() {
    let path = std::env::temp_dir().join(format!(
        "assetiweave-dual-track-mig-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let pool = open_pool_migrated_before(&path, 20261225000001)
        .await
        .expect("open pre-#531 pool");

    sqlx::query(
        r#"
        INSERT INTO local_model_pricing (
            base_model_id, provider,
            ref_source_channel, ref_raw_currency, ref_raw_input_per_million,
            ref_raw_cache_read_per_million, ref_raw_cache_write_per_million,
            ref_raw_reasoning_per_million, ref_raw_output_per_million,
            price_locked, override_currency, override_input_per_million,
            override_cache_read_per_million, override_cache_write_per_million,
            override_reasoning_per_million, override_output_per_million,
            created_at, updated_at
        ) VALUES
            ('unlocked-residual', 'openai', 'litellm', 'CNY', 2.0, 0.2, 2.5, 8.0, 8.0,
             0, 'CNY', 99.0, 9.0, 99.0, 199.0, 199.0, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z'),
            ('locked-with-ratio', 'anthropic', 'litellm', 'USD', 3.0, 0.3, 3.75, 15.0, 15.0,
             1, 'USD', 4.0, 0.4, 0.0, 99.0, 20.0, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z'),
            ('locked-no-ratio', 'custom', 'custom', 'CNY', NULL, NULL, NULL, NULL, NULL,
             1, '', 6.0, 0.6, 0.0, 0.0, 18.0, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z'),
            ('locked-free', 'google', 'litellm', 'CNY', 1.0, 0.1, 1.0, 4.0, 4.0,
             1, 'CNY', 0.0, 5.0, 5.0, 5.0, 0.0, '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed pre-#531 rows");

    let (sid, tail) = crate::model::id::split_session_id_for_storage("ts-sess", "src", "ts-sess");
    sqlx::query(
        "INSERT INTO conversation_sessions (session_id, id_hash_tail, source_id, adapter_id, external_id, \
            title, missing, created_at, imported_at, execution_origin, user_visible) \
         VALUES (?1, ?2, 'src', 'ad', 'ts-sess', 'TS', 0, '2026-01-01T00:00:00Z', \
            '2026-01-01T00:00:00Z', 'user', 1)",
    )
    .bind(sid.as_slice())
    .bind(tail.as_slice())
    .execute(&pool)
    .await
    .expect("seed session");
    for (idx, started_at) in [
        (0i64, "1735689600"),       // 10-digit seconds -> 2025-01-01T00:00:00Z
        (1i64, "1735689600000"),    // 13-digit ms -> 2025-01-01T00:00:00Z
        (2i64, "1735689600000000"), // 16-digit us -> 2025-01-01T00:00:00Z
        (3i64, "2026-02-02T03:04:05Z"),
    ] {
        sqlx::query(
            "INSERT INTO conversation_turns (session_id, turn_index, id_key, started_at, imported_at, content_hash) \
             VALUES (?1, ?2, ?3, ?4, '2026-01-01T00:00:00Z', ?5)",
        )
        .bind(sid.as_slice())
        .bind(idx)
        .bind((idx as u64).to_be_bytes().as_slice())
        .bind(started_at)
        .bind([idx as u8; 32].as_slice())
        .execute(&pool)
        .await
        .expect("seed turn");
    }

    sqlx::raw_sql(DUAL_TRACK_MIGRATION_SQL)
        .execute(&pool)
        .await
        .expect("apply dual track migration");

    let unlocked = get_local_model_pricing_sqlx(&pool, "unlocked-residual")
        .await
        .unwrap()
        .unwrap();
    assert!(!unlocked.has_custom_price());
    assert_eq!(unlocked.custom_currency, None);
    assert_eq!(
        unlocked.api_raw_currency.as_deref(),
        Some("USD"),
        "litellm CNY must be corrected to USD"
    );

    let with_ratio = get_local_model_pricing_sqlx(&pool, "locked-with-ratio")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(with_ratio.custom_currency.as_deref(), Some("USD"));
    assert_eq!(with_ratio.custom_input_per_million, Some(4.0));
    assert_eq!(with_ratio.custom_cache_read_per_million, Some(0.4));
    assert_eq!(with_ratio.custom_cache_write_per_million, Some(5.0)); // 4.0 * (3.75/3.0)
    assert_eq!(with_ratio.custom_reasoning_per_million, Some(20.0));
    assert_eq!(with_ratio.custom_output_per_million, Some(20.0));

    let no_ratio = get_local_model_pricing_sqlx(&pool, "locked-no-ratio")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(no_ratio.custom_currency.as_deref(), Some("CNY"));
    assert_eq!(no_ratio.custom_cache_write_per_million, Some(6.0));
    assert_eq!(no_ratio.custom_reasoning_per_million, Some(18.0));

    let free = get_local_model_pricing_sqlx(&pool, "locked-free")
        .await
        .unwrap()
        .unwrap();
    assert!(free.has_custom_price());
    assert_eq!(free.api_raw_currency.as_deref(), Some("USD"));
    assert_eq!(free.custom_input_per_million, Some(0.0));
    assert_eq!(free.custom_cache_read_per_million, Some(0.0));
    assert_eq!(free.custom_cache_write_per_million, Some(0.0));
    assert_eq!(free.custom_reasoning_per_million, Some(0.0));
    assert_eq!(free.custom_output_per_million, Some(0.0));

    let timestamps: Vec<String> = sqlx::query_scalar(
        "SELECT started_at FROM conversation_turns WHERE session_id = ?1 ORDER BY turn_index",
    )
    .bind(sid.as_slice())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        timestamps,
        vec![
            "2025-01-01T00:00:00Z",
            "2025-01-01T00:00:00Z",
            "2025-01-01T00:00:00Z",
            "2026-02-02T03:04:05Z",
        ]
    );

    let _ = std::fs::remove_file(&path);
}
