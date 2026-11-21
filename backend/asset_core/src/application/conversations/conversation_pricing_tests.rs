use super::*;
use crate::backend::domain::conversations::local_pricing::TokenUsage;
use crate::backend::domain::conversations::pricing::RemoteReferenceEntry;
use crate::backend::infrastructure::conversations::pricing_cache::PricingCache;
use crate::backend::infrastructure::conversations::pricing_fetcher::{
    PricingSourceChannel, TieredFetchOutcome,
};
use crate::backend::store::conversations::local_model_binding_repo::load_local_model_bindings_sqlx;
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
    upsert_local_override_price_sqlx, upsert_local_ref_price_sqlx, LocalOverridePrice,
    LocalReferencePrice,
};
use crate::backend::store::conversations::usage_daily_repo::{
    replace_usage_daily_for_source_since_sqlx, UsageDailyRow,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

async fn temp_service() -> AppService {
    let dir =
        std::env::temp_dir().join(format!("assetiweave-pricing-app-{}", uuid::Uuid::new_v4()));
    AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service")
}

fn reference_entry(base: &str, input: f64, output: f64) -> RemoteReferenceEntry {
    RemoteReferenceEntry {
        base_model_id: base.to_string(),
        provider: "acme".to_string(),
        raw_currency: "USD".to_string(),
        raw_input_per_million: input,
        raw_output_per_million: output,
        ..Default::default()
    }
}

fn outcome(
    channel: PricingSourceChannel,
    entries: Vec<RemoteReferenceEntry>,
    rate: f64,
    downgraded: bool,
) -> TieredFetchOutcome {
    TieredFetchOutcome {
        channel,
        entries,
        rate,
        catalog_version: "test-catalog".to_string(),
        downgraded,
        warning: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lazy_pricing_fetches_once_then_respects_cooldown() {
    let service = temp_service().await;
    let calls = Arc::new(AtomicUsize::new(0));

    let c1 = calls.clone();
    let fetcher = move |rate: f64| {
        c1.fetch_add(1, Ordering::SeqCst);
        (
            rate,
            outcome(
                PricingSourceChannel::LiteLlm,
                vec![reference_entry("novel-model-abc", 2.0, 8.0)],
                rate,
                false,
            ),
        )
    };

    let written = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "novel-model-abc".to_string())],
            fetcher,
        )
        .await
        .expect("lazy fetch");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "fetcher must run once");
    assert_eq!(written, 1, "exactly one local row is written");

    let rows = load_local_model_pricing_sqlx(service.db.pool(), service.tenant_id())
        .await
        .expect("load local pricing");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].base_model_id, "novel-model-abc");
    assert_eq!(rows[0].ref_raw_currency.as_deref(), Some("USD"));
    assert_eq!(rows[0].ref_raw_input_per_million, Some(2.0));

    let cache = PricingCache::for_db_path(&service.db_path);
    assert!(cache.path().exists(), "cache file must be written");
    let loaded = cache.load();
    assert!(
        !loaded.entries.is_empty(),
        "cache entries must be non-empty"
    );
    assert!(loaded.fetched_at().is_some(), "cache fetched_at must parse");

    // Second trigger: the model is now locally priced (and the cache is fresh) → no fetch.
    let c2 = calls.clone();
    let second = move |rate: f64| {
        c2.fetch_add(1, Ordering::SeqCst);
        (
            rate,
            outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
        )
    };
    let written_again = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "novel-model-abc".to_string())],
            second,
        )
        .await
        .expect("second lazy fetch");
    assert_eq!(written_again, 0);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "cooldown/local hit must not call the fetcher again"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_lazy_fetch_still_starts_cooldown() {
    let service = temp_service().await;
    let calls = Arc::new(AtomicUsize::new(0));

    let c1 = calls.clone();
    let failing = move |rate: f64| {
        c1.fetch_add(1, Ordering::SeqCst);
        (
            rate,
            outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
        )
    };
    let written = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "unreachable-model".to_string())],
            failing,
        )
        .await
        .expect("first lazy fetch");
    assert_eq!(written, 0, "a downgraded fetch writes no reference row");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let cache = PricingCache::for_db_path(&service.db_path);
    assert!(
        cache.load().fetched_at().is_some(),
        "a failed remote attempt must still advance the cache fetched_at"
    );

    let c2 = calls.clone();
    let second = move |rate: f64| {
        c2.fetch_add(1, Ordering::SeqCst);
        (
            rate,
            outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
        )
    };
    let written_again = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "unreachable-model".to_string())],
            second,
        )
        .await
        .expect("second lazy fetch");
    assert_eq!(written_again, 0);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a failed fetch must still start the cooldown instead of retrying every scan"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn corrupt_cache_degrades_and_still_prices() {
    let service = temp_service().await;
    let cache = PricingCache::for_db_path(&service.db_path);
    std::fs::create_dir_all(cache.path().parent().unwrap()).unwrap();
    std::fs::write(cache.path(), b"{ corrupt").unwrap();

    let written = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "another-novel-model".to_string())],
            move |rate: f64| {
                (
                    rate,
                    outcome(
                        PricingSourceChannel::LiteLlm,
                        vec![reference_entry("another-novel-model", 1.0, 2.0)],
                        rate,
                        false,
                    ),
                )
            },
        )
        .await
        .expect("pricing must recover from a corrupt cache");
    assert_eq!(written, 1);
    assert!(!cache.load().entries.is_empty(), "cache must be repaired");
}

#[tokio::test(flavor = "multi_thread")]
async fn online_sync_never_overrides_user_intent() {
    let service = temp_service().await;
    let pool = service.db.pool();
    let tenant = service.tenant_id();

    upsert_local_override_price_sqlx(
        pool,
        tenant,
        "gpt-4o",
        &LocalOverridePrice {
            currency: "CNY".to_string(),
            input_per_million: 9.0,
            cache_read_per_million: 1.0,
            cache_write_per_million: 9.0,
            reasoning_per_million: 99.0,
            output_per_million: 99.0,
        },
    )
    .await
    .expect("seed locked override");
    let before = get_local_model_pricing_sqlx(pool, tenant, "gpt-4o")
        .await
        .expect("read before")
        .expect("row exists");

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, move |rate: f64| {
            (
                rate,
                outcome(
                    PricingSourceChannel::LiteLlm,
                    vec![reference_entry("gpt-4o", 3.0, 12.0)],
                    rate,
                    false,
                ),
            )
        })
        .expect("start sync");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("sync finished");

    let after = get_local_model_pricing_sqlx(pool, tenant, "gpt-4o")
        .await
        .expect("read after")
        .expect("row exists");

    assert!(after.price_locked, "lock must be preserved");
    assert_eq!(
        after.override_input_per_million, before.override_input_per_million,
        "override input must be byte-identical"
    );
    assert_eq!(
        after.override_output_per_million, before.override_output_per_million,
        "override output must be byte-identical"
    );
    assert_eq!(
        after.ref_raw_input_per_million,
        Some(3.0),
        "reference price must be refreshed"
    );
    assert_ne!(
        after.ref_raw_input_per_million,
        before.ref_raw_input_per_million
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn exchange_rate_changes_cost_without_touching_usage_rows() {
    let service = temp_service().await;
    let pool = service.db.pool();
    let tenant = service.tenant_id();

    let mut daily = UsageDailyRow::new(tenant, "2026-11-15", "src-1", "", "acme", "rate-model");
    daily.requests_count = 1;
    daily.input_tokens = 1_000_000;
    daily.adapter_id = "adapter-1".to_string();
    replace_usage_daily_for_source_since_sqlx(pool, tenant, "src-1", "2026-11-15", &[daily])
        .await
        .expect("seed daily usage row");

    upsert_local_ref_price_sqlx(
        pool,
        tenant,
        "rate-model",
        &LocalReferencePrice {
            provider: "acme".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(2.0),
            cache_read_per_million: Some(0.0),
            cache_write_per_million: Some(0.0),
            reasoning_per_million: Some(0.0),
            output_per_million: Some(0.0),
            synced_at: Some("2026-11-15T00:00:00Z".to_string()),
        },
    )
    .await
    .expect("seed local reference");

    let updated_before = read_usage_row_updated_at(&service, "rate-model").await;

    service
        .set_model_pricing_exchange_rate(7.0)
        .await
        .expect("set rate 7");
    let resolver_at_7 = load_local_pricing_resolver_sqlx(pool, tenant, 7.0)
        .await
        .expect("resolver at 7");
    let cost_at_7 = resolver_at_7
        .estimate_cost(
            "acme",
            "rate-model",
            &TokenUsage {
                input: 1_000_000,
                ..Default::default()
            },
        )
        .expect("cost at 7")
        .cost_cny;

    service
        .set_model_pricing_exchange_rate(8.0)
        .await
        .expect("set rate 8");
    let resolver_at_8 = load_local_pricing_resolver_sqlx(pool, tenant, 8.0)
        .await
        .expect("resolver at 8");
    let cost_at_8 = resolver_at_8
        .estimate_cost(
            "acme",
            "rate-model",
            &TokenUsage {
                input: 1_000_000,
                ..Default::default()
            },
        )
        .expect("cost at 8")
        .cost_cny;

    assert!((cost_at_7 - 14.0).abs() < 1e-6, "2 USD × 7 = ¥14");
    assert!((cost_at_8 - 16.0).abs() < 1e-6, "2 USD × 8 = ¥16");

    let updated_after = read_usage_row_updated_at(&service, "rate-model").await;
    assert_eq!(
        updated_after, updated_before,
        "no UPDATE may touch daily usage rows on rate change"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pricing_catalog_payload_carries_local_models_only() {
    let service = temp_service().await;
    upsert_local_ref_price_sqlx(
        service.db.pool(),
        service.tenant_id(),
        "locally-used-model",
        &LocalReferencePrice {
            provider: "acme".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(1.0),
            output_per_million: Some(2.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed local ref price");

    let catalog = service.get_model_pricing_catalog().await.expect("catalog");
    assert_eq!(catalog.local_models.len(), 1);
    assert_eq!(catalog.local_models[0].raw_model, "locally-used-model");

    let payload = serde_json::to_value(&catalog).expect("serialize catalog");
    let object = payload.as_object().expect("catalog object");
    assert!(
        !object.contains_key("models"),
        "catalog payload must not carry a whole-network model list: {payload}"
    );
    assert!(object.contains_key("localModels"));

    let status = service
        .get_model_pricing_status()
        .await
        .expect("pricing status");
    assert_eq!(status.local_models_count, 1);
    let status_payload = serde_json::to_value(&status).expect("serialize status");
    assert!(
        !status_payload
            .as_object()
            .expect("status object")
            .contains_key("modelsCount"),
        "status payload must not expose a whole-network count: {status_payload}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_rows_dedupe_usage_and_local_pricing_by_base_id() {
    let service = temp_service().await;
    let pool = service.db.pool();
    let tenant = service.tenant_id();

    let mut daily = UsageDailyRow::new(tenant, "2026-11-15", "src-1", "", "acme", "dup-model");
    daily.requests_count = 1;
    daily.input_tokens = 1_000;
    daily.adapter_id = "adapter-1".to_string();
    replace_usage_daily_for_source_since_sqlx(pool, tenant, "src-1", "2026-11-15", &[daily])
        .await
        .expect("seed daily usage row");

    upsert_local_ref_price_sqlx(
        pool,
        tenant,
        "dup-model",
        &LocalReferencePrice {
            provider: "acme".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(2.0),
            output_per_million: Some(8.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed local reference");

    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("pricing catalog");
    assert_eq!(
        catalog.local_models.len(),
        1,
        "a lazily priced model that also appears in the usage rollup must only show once: {:?}",
        catalog.local_models
    );
    assert_eq!(
        catalog.local_models[0].matched_model_id.as_deref(),
        Some("dup-model")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rebind_unknown_base_id_prices_it_once_then_binds() {
    let service = temp_service().await;
    let calls = Arc::new(AtomicUsize::new(0));

    let c1 = calls.clone();
    let fetcher = move |rate: f64| {
        c1.fetch_add(1, Ordering::SeqCst);
        (
            rate,
            outcome(
                PricingSourceChannel::LiteLlm,
                vec![reference_entry("brand-new-base", 4.0, 16.0)],
                rate,
                false,
            ),
        )
    };

    let (status, handle) = service
        .rebind_model_pricing_alias_with_fetcher(
            "vendor/raw-model-x".to_string(),
            Some("brand-new-base".to_string()),
            fetcher,
        )
        .await
        .expect("rebind unknown base id");
    let handle = handle.expect("pricing pipeline task must be spawned");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("rebind pricing task finished");

    assert_eq!(calls.load(Ordering::SeqCst), 1, "fetcher must run once");
    assert_eq!(
        status.local_models_count, 0,
        "the synchronous status is built before the async pricing task lands"
    );
    let status_after = service
        .get_model_pricing_status()
        .await
        .expect("status after pricing task");
    assert_eq!(status_after.local_models_count, 1);

    let rows = load_local_model_pricing_sqlx(service.db.pool(), service.tenant_id())
        .await
        .expect("load local pricing");
    assert_eq!(rows.len(), 1, "exactly one local_model_pricing row");
    assert_eq!(rows[0].base_model_id, "brand-new-base");
    assert_eq!(rows[0].ref_raw_input_per_million, Some(4.0));
    assert_eq!(rows[0].ref_raw_output_per_million, Some(16.0));

    let bindings = load_local_model_bindings_sqlx(service.db.pool(), service.tenant_id())
        .await
        .expect("load bindings");
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].raw_model, "vendor/raw-model-x");
    assert_eq!(
        bindings[0].target_base_model_id.as_deref(),
        Some("brand-new-base")
    );
}

async fn read_usage_row_updated_at(service: &AppService, model: &str) -> String {
    sqlx::query_scalar::<_, String>(
        "SELECT updated_at FROM conversation_usage_daily \
         WHERE tenant_id = ? AND model = ? LIMIT 1",
    )
    .bind(service.tenant_id())
    .bind(model)
    .fetch_one(service.db.pool())
    .await
    .expect("daily usage row exists")
}
