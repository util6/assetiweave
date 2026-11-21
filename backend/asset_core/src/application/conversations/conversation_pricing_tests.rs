use super::*;
use crate::backend::domain::conversations::local_pricing::TokenUsage;
use crate::backend::domain::conversations::pricing::RemoteReferenceEntry;
use crate::backend::infrastructure::conversations::pricing_cache::PricingCache;
use crate::backend::infrastructure::conversations::pricing_fetcher::{
    PricingSourceChannel, TieredFetchOutcome,
};
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
    upsert_local_override_price_sqlx, upsert_local_ref_price_sqlx, LocalOverridePrice,
    LocalReferencePrice,
};
use crate::backend::store::conversations::usage_repo::{
    upsert_usage_events_sqlx, RawUsageEventInput,
};
use sqlx::Row as _;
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

    upsert_usage_events_sqlx(
        pool,
        tenant,
        "src-1",
        "adapter-1",
        &[RawUsageEventInput {
            external_event_id: "ev-rate".to_string(),
            session_id: Some("sess-rate".to_string()),
            turn_id: None,
            logical_request_id: None,
            attempt_index: None,
            timestamp: "2026-11-15T10:00:00Z".to_string(),
            provider: "acme".to_string(),
            model: "rate-model".to_string(),
            status: Some("completed".to_string()),
            input_tokens: 1_000_000,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            reasoning_tokens: 0,
            output_tokens: 0,
            host_reported_cost: None,
            currency: None,
        }],
        None,
    )
    .await
    .expect("seed usage event");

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

    let (cost_before, updated_before) = read_usage_row(&service, "ev-rate").await;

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

    let (cost_after, updated_after) = read_usage_row(&service, "ev-rate").await;
    assert_eq!(
        cost_after, cost_before,
        "no historical recalculation may modify usage rows"
    );
    assert_eq!(
        updated_after, updated_before,
        "no UPDATE may touch usage rows on rate change"
    );
}

async fn read_usage_row(service: &AppService, external_event_id: &str) -> (Option<f64>, String) {
    let row = sqlx::query(
        "SELECT catalog_estimated_cost, updated_at FROM conversation_usage_events \
         WHERE tenant_id = ? AND external_event_id = ? LIMIT 1",
    )
    .bind(service.tenant_id())
    .bind(external_event_id)
    .fetch_one(service.db.pool())
    .await
    .expect("usage row exists");
    (
        row.get::<Option<f64>, _>("catalog_estimated_cost"),
        row.get::<String, _>("updated_at"),
    )
}
