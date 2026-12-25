#[cfg(test)]
use crate::test_harness::AppService;

use super::*;
use crate::model::ConversationRecordKind;
use crate::pricing::local_model_binding_repo::load_local_model_bindings_sqlx;
use crate::pricing::local_pricing::TokenUsage;
use crate::pricing::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, load_local_pricing_resolver_sqlx,
    upsert_local_api_price_sqlx, upsert_local_custom_price_sqlx, LocalApiPrice, LocalCustomPrice,
};
use crate::pricing::pricing::RemoteReferenceEntry;
use crate::pricing::pricing_cache::PricingCache;
use crate::pricing::pricing_fetcher::{PricingSourceChannel, TieredFetchOutcome};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Four spellings of the same base model: two display names, two hyphen ids with
/// thinking tiers. All must stay separate rows and merge onto `gemini-4-neon`.
const NEON_ALIASES: [&str; 4] = [
    "Gemini 4 Neon (High)",
    "Gemini 4 Neon (XHigh)",
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
];

const NEON_BASE: &str = "gemini-4-neon";
/// `2 USD` at the default 7.25 rate, as raw and CNY prices.
const NEON_REFERENCE_INPUT_USD: f64 = 2.0;
const NEON_REFERENCE_OUTPUT_USD: f64 = 8.0;
const NEON_REFERENCE_INPUT_CNY: f64 = 14.5;

async fn seed_neon_aliases(service: &AppService) {
    for (index, raw) in NEON_ALIASES.iter().enumerate() {
        seed_usage_turn_at(
            service,
            &format!("neon-turn-{index}"),
            index as i64,
            "acme",
            raw,
        )
        .await;
    }
}

fn entry_for<'a>(catalog: &'a ModelPricingCatalogDto, raw_model: &str) -> &'a ModelPriceEntryDto {
    catalog
        .local_models
        .iter()
        .find(|entry| entry.raw_model == raw_model)
        .unwrap_or_else(|| {
            panic!(
                "missing raw model {raw_model:?} in {:?}",
                catalog
                    .local_models
                    .iter()
                    .map(|entry| entry.raw_model.as_str())
                    .collect::<Vec<_>>()
            )
        })
}

/// Seeds one turn carrying usage so the pricing layer sees `(provider, model)`.
async fn seed_usage_turn(service: &AppService, turn_id: &str, provider: &str, model: &str) {
    seed_usage_turn_at(service, turn_id, 0, provider, model).await;
}

async fn ensure_pricing_session(
    pool: &sqlx::SqlitePool,
    kind: ConversationRecordKind,
    id_hint: &str,
    source_id: &str,
    external_id: &str,
) -> (String, crate::model::id::SessionIdBytes) {
    let (head, tail) =
        crate::model::id::split_session_id_for_storage(id_hint, source_id, external_id);
    let canonical = crate::model::id::format_canonical_session_id(kind, &head, &tail);
    let table = match kind {
        ConversationRecordKind::Session => "conversation_sessions",
        ConversationRecordKind::Web => "web_record_sessions",
    };
    let exists: Option<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT 1 FROM {table} WHERE session_id = ?1 LIMIT 1"
    )))
    .bind(head.as_slice())
    .fetch_optional(pool)
    .await
    .expect("check pricing session");
    if exists.is_none() {
        crate::test_support::seed_three_tier_session_sqlx(
            pool,
            &crate::test_support::SeedSessionRow {
                kind,
                id_hint,
                source_id,
                adapter_id: "pricing-test",
                external_id,
                title: external_id,
                created_at: "2026-11-15T00:00:00Z",
                imported_at: "2026-11-15T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("seed pricing session");
    }
    (canonical, head)
}

/// Same as [`seed_usage_turn`] with an explicit `turn_index`, so several turns can
/// share the test session.
async fn seed_usage_turn_at(
    service: &AppService,
    _turn_id: &str,
    turn_index: i64,
    provider: &str,
    model: &str,
) {
    let (canonical, head) = ensure_pricing_session(
        service.db.pool(),
        ConversationRecordKind::Session,
        "usage-session",
        "pricing-src",
        "usage-session",
    )
    .await;
    crate::test_support::seed_three_tier_turn_sqlx(
        service.db.pool(),
        &crate::test_support::SeedTurnRow {
            kind: ConversationRecordKind::Session,
            session_id: head,
            canonical_session_id: &canonical,
            turn_index,
            prompt: "q",
            started_at: "2026-11-15T00:00:00Z",
            imported_at: "2026-11-15T00:00:00Z",
            model: Some(model),
            usage: crate::pricing::usage::TurnUsage::decode_json(&format!(
                r#"{{"in":1000,"p":"{provider}"}}"#
            )),
            ..Default::default()
        },
    )
    .await
    .expect("seed usage turn");
}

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

    let rows = load_local_model_pricing_sqlx(service.db.pool())
        .await
        .expect("load local pricing");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].base_model_id, "novel-model-abc");
    assert_eq!(rows[0].api_raw_currency.as_deref(), Some("USD"));
    assert_eq!(rows[0].api_raw_input_per_million, Some(2.0));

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
    let _tenant = "default";

    upsert_local_custom_price_sqlx(
        pool,
        "gpt-4o",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 9.0,
            cache_read_per_million: 1.0,
            cache_write_per_million: 9.0,
            reasoning_per_million: 99.0,
            output_per_million: 99.0,
        },
    )
    .await
    .expect("seed custom price");
    let before = get_local_model_pricing_sqlx(pool, "gpt-4o")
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

    let after = get_local_model_pricing_sqlx(pool, "gpt-4o")
        .await
        .expect("read after")
        .expect("row exists");

    assert!(after.has_custom_price(), "custom price must be preserved");
    assert_eq!(
        after.custom_input_per_million, before.custom_input_per_million,
        "custom input must be byte-identical"
    );
    assert_eq!(
        after.custom_output_per_million, before.custom_output_per_million,
        "custom output must be byte-identical"
    );
    assert_eq!(
        after.api_raw_input_per_million,
        Some(3.0),
        "api price must be refreshed"
    );
    assert_ne!(
        after.api_raw_input_per_million,
        before.api_raw_input_per_million
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn exchange_rate_changes_cost_without_touching_usage_rows() {
    let service = temp_service().await;
    let pool = service.db.pool();
    let _tenant = "default";

    seed_usage_turn(&service, "rate-turn", "acme", "rate-model").await;

    upsert_local_api_price_sqlx(
        pool,
        "rate-model",
        &LocalApiPrice {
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
    .expect("seed local api");
    upsert_local_custom_price_sqlx(
        pool,
        "rate-model",
        &LocalCustomPrice {
            currency: "USD".to_string(),
            input_per_million: 1.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 0.0,
        },
    )
    .await
    .expect("seed usd custom");

    let usage_before = read_turn_usage_json(&service, "rate-turn").await;
    let usage = TokenUsage {
        input: 1_000_000,
        ..Default::default()
    };

    service
        .set_model_pricing_exchange_rate(7.0)
        .await
        .expect("set rate 7");
    let resolver_at_7 = load_local_pricing_resolver_sqlx(pool, 7.0)
        .await
        .expect("resolver at 7");
    let api_at_7 = resolver_at_7
        .resolve_api("acme", "rate-model")
        .expect("api at 7")
        .prices
        .cost_cny(&usage);
    let custom_at_7 = resolver_at_7
        .resolve_custom("rate-model")
        .expect("custom at 7")
        .prices
        .cost_cny(&usage);

    service
        .set_model_pricing_exchange_rate(8.0)
        .await
        .expect("set rate 8");
    let resolver_at_8 = load_local_pricing_resolver_sqlx(pool, 8.0)
        .await
        .expect("resolver at 8");
    let api_at_8 = resolver_at_8
        .resolve_api("acme", "rate-model")
        .expect("api at 8")
        .prices
        .cost_cny(&usage);
    let custom_at_8 = resolver_at_8
        .resolve_custom("rate-model")
        .expect("custom at 8")
        .prices
        .cost_cny(&usage);

    assert!((api_at_7 - 14.0).abs() < 1e-6, "2 USD × 7 = ¥14");
    assert!((api_at_8 - 16.0).abs() < 1e-6, "2 USD × 8 = ¥16");
    assert!((custom_at_7 - 7.0).abs() < 1e-6, "1 USD × 7 = ¥7");
    assert!((custom_at_8 - 8.0).abs() < 1e-6, "1 USD × 8 = ¥8");

    let usage_after = read_turn_usage_json(&service, "rate-turn").await;
    assert_eq!(
        usage_after, usage_before,
        "no UPDATE may touch turn usage rows on rate change"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pricing_catalog_payload_carries_local_models_only() {
    let service = temp_service().await;
    upsert_local_api_price_sqlx(
        service.db.pool(),
        "locally-used-model",
        &LocalApiPrice {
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
async fn settings_rows_merge_usage_and_local_pricing_on_the_same_raw_model() {
    let service = temp_service().await;
    let pool = service.db.pool();
    let _tenant = "default";

    seed_usage_turn(&service, "dup-turn", "acme", "dup-model").await;

    upsert_local_api_price_sqlx(
        pool,
        "dup-model",
        &LocalApiPrice {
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
        "one raw model with both usage and a pricing row must still be one row: {:?}",
        catalog.local_models
    );
    assert_eq!(
        catalog.local_models[0].matched_model_id.as_deref(),
        Some("dup-model")
    );

    let rows = load_local_model_pricing_sqlx(pool)
        .await
        .expect("load local pricing");
    assert_eq!(
        rows.len(),
        1,
        "the priced base is not duplicated as an orphan"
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
        status.local_models_count, 1,
        "the rebind ledger row is visible immediately, before the async pricing lands"
    );
    let status_after = service
        .get_model_pricing_status()
        .await
        .expect("status after pricing task");
    assert_eq!(status_after.local_models_count, 1);

    let rows = load_local_model_pricing_sqlx(service.db.pool())
        .await
        .expect("load local pricing");
    assert_eq!(rows.len(), 1, "exactly one local_model_pricing row");
    assert_eq!(rows[0].base_model_id, "brand-new-base");
    assert_eq!(rows[0].api_raw_input_per_million, Some(4.0));
    assert_eq!(rows[0].api_raw_output_per_million, Some(16.0));

    let bindings = load_local_model_bindings_sqlx(service.db.pool())
        .await
        .expect("load bindings");
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].raw_model, "vendor/raw-model-x");
    assert_eq!(
        bindings[0].target_base_model_id.as_deref(),
        Some("brand-new-base")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn unpriced_aliases_are_one_row_each_sharing_one_base() {
    let service = temp_service().await;
    seed_neon_aliases(&service).await;

    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("pricing catalog");
    assert_eq!(
        catalog.local_models.len(),
        NEON_ALIASES.len(),
        "every raw spelling must keep its own row: {:?}",
        catalog.local_models
    );

    for raw in NEON_ALIASES {
        let entry = entry_for(&catalog, raw);
        assert_eq!(
            entry.matched_model_id.as_deref(),
            Some(NEON_BASE),
            "{raw} must merge onto the canonical base"
        );
        assert_eq!(entry.match_source, "auto_matched", "{raw}");
        assert!(
            !entry.has_custom_price
                && entry.input_per_million == 0.0
                && entry.output_per_million == 0.0,
            "{raw} is unpriced but must still be listed with its base id"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn editing_one_alias_prices_every_alias_and_writes_one_canonical_row() {
    let service = temp_service().await;
    seed_neon_aliases(&service).await;

    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("pricing catalog");
    let mut edited = entry_for(&catalog, "Gemini 4 Neon (High)").clone();
    edited.input_per_million = 10.0;
    edited.output_per_million = 20.0;
    service
        .save_model_price_entry(edited)
        .await
        .expect("save edited price");

    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("pricing catalog after edit");
    assert_eq!(catalog.local_models.len(), NEON_ALIASES.len());
    for raw in NEON_ALIASES {
        let entry = entry_for(&catalog, raw);
        assert_eq!(entry.input_per_million, 10.0, "{raw} must follow the base");
        assert_eq!(entry.output_per_million, 20.0, "{raw} must follow the base");
        assert!(entry.has_custom_price, "{raw}");
        assert_eq!(entry.matched_model_id.as_deref(), Some(NEON_BASE));
    }

    let rows = load_local_model_pricing_sqlx(service.db.pool())
        .await
        .expect("load local pricing");
    let bases: Vec<&str> = rows.iter().map(|row| row.base_model_id.as_str()).collect();
    assert_eq!(
        bases,
        vec![NEON_BASE],
        "a display name must never become a local_model_pricing key"
    );
    assert_eq!(rows[0].custom_input_per_million, Some(10.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn filling_and_clearing_custom_price_preserves_api_track_and_currency() {
    let service = temp_service().await;
    seed_neon_aliases(&service).await;
    upsert_local_api_price_sqlx(
        service.db.pool(),
        NEON_BASE,
        &LocalApiPrice {
            provider: "acme".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(NEON_REFERENCE_INPUT_USD),
            cache_read_per_million: Some(0.2),
            cache_write_per_million: Some(2.5),
            reasoning_per_million: Some(8.0),
            output_per_million: Some(NEON_REFERENCE_OUTPUT_USD),
            ..Default::default()
        },
    )
    .await
    .expect("seed api price");

    let fill = service
        .fill_missing_custom_prices_from_api()
        .await
        .expect("fill missing");
    assert_eq!(fill.filled_count, 1);

    let row = get_local_model_pricing_sqlx(service.db.pool(), NEON_BASE)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.custom_currency.as_deref(), Some("USD"));
    assert_eq!(row.custom_input_per_million, Some(NEON_REFERENCE_INPUT_USD));
    assert_eq!(row.custom_cache_write_per_million, Some(2.5));
    assert_eq!(row.custom_reasoning_per_million, Some(8.0));

    let filled_catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after fill");
    for raw in NEON_ALIASES {
        let entry = entry_for(&filled_catalog, raw);
        assert!(entry.has_custom_price, "{raw}");
        assert_eq!(entry.input_per_million, NEON_REFERENCE_INPUT_CNY, "{raw}");
    }

    // Exchange rate change drives the filled USD custom price too.
    service
        .set_model_pricing_exchange_rate(8.0)
        .await
        .expect("set rate 8");
    let at_8 = service.get_model_pricing_catalog().await.unwrap();
    assert_eq!(
        entry_for(&at_8, "Gemini 4 Neon (High)").input_per_million,
        16.0
    );

    // Clear custom reverts to API price while keeping the API row intact.
    service
        .clear_model_custom_price(NEON_BASE.to_string())
        .await
        .expect("clear custom");
    let cleared = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after clear");
    for raw in NEON_ALIASES {
        let entry = entry_for(&cleared, raw);
        assert!(!entry.has_custom_price, "{raw}");
        assert_eq!(entry.input_per_million, 16.0, "{raw} shows API price at 8");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_rebind_and_ignore_reverts_the_ledger_to_auto() {
    let service = temp_service().await;
    let raw = "Gemini 4 Neon (High)";

    let (_, handle) = service
        .rebind_model_pricing_alias_with_fetcher(
            raw.to_string(),
            Some(NEON_BASE.to_string()),
            |rate: f64| {
                (
                    rate,
                    outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
                )
            },
        )
        .await
        .expect("rebind");
    if let Some(handle) = handle {
        handle
            .wait_until_finished(service.runtime.task_runtime())
            .await
            .expect("rebind pricing task finished");
    }
    let bindings = load_local_model_bindings_sqlx(service.db.pool())
        .await
        .expect("load bindings");
    assert_eq!(bindings.len(), 1);
    assert_eq!(
        bindings[0].action,
        crate::pricing::local_model_binding_repo::LocalBindingAction::Rebind
    );

    let (_, handle) = service
        .rebind_model_pricing_alias_with_fetcher(raw.to_string(), None, |rate: f64| {
            (
                rate,
                outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
            )
        })
        .await
        .expect("cancel rebind");
    assert!(
        handle.is_none(),
        "cancelling a rebind spawns no pricing task"
    );
    let bindings = load_local_model_bindings_sqlx(service.db.pool())
        .await
        .expect("load bindings after cancel");
    assert_eq!(
        bindings.len(),
        1,
        "cancel rebind must keep the ledger row instead of deleting it"
    );
    assert_eq!(
        bindings[0].action,
        crate::pricing::local_model_binding_repo::LocalBindingAction::Auto
    );
    assert_eq!(bindings[0].target_base_model_id.as_deref(), Some(NEON_BASE));
    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after cancel rebind");
    let entry = entry_for(&catalog, raw);
    assert_eq!(entry.match_source, "auto_matched");
    assert!(!entry.is_manual_rebind);

    service
        .set_model_pricing_ignored(raw.to_string(), Some("acme".to_string()), true)
        .await
        .expect("ignore");
    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog while ignored");
    let entry = entry_for(&catalog, raw);
    assert!(entry.is_ignored);
    assert_eq!(entry.match_source, "ignored");
    assert_eq!(entry.matched_model_id, None);

    service
        .set_model_pricing_ignored(raw.to_string(), Some("acme".to_string()), false)
        .await
        .expect("cancel ignore");
    let bindings = load_local_model_bindings_sqlx(service.db.pool())
        .await
        .expect("load bindings after cancel ignore");
    assert_eq!(bindings.len(), 1);
    assert_eq!(
        bindings[0].action,
        crate::pricing::local_model_binding_repo::LocalBindingAction::Auto
    );
    assert_eq!(bindings[0].provider, "acme");
    assert_eq!(bindings[0].target_base_model_id.as_deref(), Some(NEON_BASE));
    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after cancel ignore");
    let entry = entry_for(&catalog, raw);
    assert_eq!(entry.match_source, "auto_matched");
    assert!(!entry.is_ignored);
}

#[tokio::test(flavor = "multi_thread")]
async fn orphan_locked_base_stays_in_the_catalog() {
    let service = temp_service().await;
    upsert_local_custom_price_sqlx(
        service.db.pool(),
        "legacy-locked-base",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 5.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 9.0,
        },
    )
    .await
    .expect("seed orphan custom price");

    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("pricing catalog");
    assert_eq!(
        catalog.local_models.len(),
        1,
        "a custom base with no raw model must stay visible: {:?}",
        catalog.local_models
    );
    let entry = &catalog.local_models[0];
    assert_eq!(entry.raw_model, "legacy-locked-base");
    assert!(entry.has_custom_price);
    assert_eq!(entry.input_per_million, 5.0);
    assert_eq!(entry.output_per_million, 9.0);

    let status = service
        .get_model_pricing_status()
        .await
        .expect("pricing status");
    assert_eq!(status.local_models_count, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn lazy_pricing_keys_the_remote_hit_by_canonical_base() {
    let service = temp_service().await;
    let written = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "Gemini 4 Neon (High)".to_string())],
            |rate: f64| {
                (
                    rate,
                    outcome(
                        PricingSourceChannel::LiteLlm,
                        vec![reference_entry(
                            NEON_BASE,
                            NEON_REFERENCE_INPUT_USD,
                            NEON_REFERENCE_OUTPUT_USD,
                        )],
                        rate,
                        false,
                    ),
                )
            },
        )
        .await
        .expect("lazy pricing");
    assert_eq!(written, 1);

    let rows = load_local_model_pricing_sqlx(service.db.pool())
        .await
        .expect("load local pricing");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].base_model_id, NEON_BASE,
        "a display name must never be written as a local_model_pricing key"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn display_name_pricing_row_never_satisfies_the_canonical_base() {
    let service = temp_service().await;
    upsert_local_api_price_sqlx(
        service.db.pool(),
        "gemini 4 neon (high)",
        &LocalApiPrice {
            provider: "acme".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(1.0),
            output_per_million: Some(2.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed legacy display-name row");

    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "Gemini 4 Neon (High)".to_string())],
            move |rate: f64| {
                counted.fetch_add(1, Ordering::SeqCst);
                (
                    rate,
                    outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
                )
            },
        )
        .await
        .expect("lazy pricing");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a legacy display-name row must not shadow the canonical base"
    );
}

async fn read_turn_usage_json(service: &AppService, _turn_id: &str) -> String {
    let (head, _) = crate::model::id::split_session_id_for_storage(
        "usage-session",
        "pricing-src",
        "usage-session",
    );
    sqlx::query_scalar::<_, String>(
        "SELECT usage_json FROM conversation_turns \
         WHERE session_id = ?1 AND turn_index = 0 LIMIT 1",
    )
    .bind(head.as_slice())
    .fetch_one(service.db.pool())
    .await
    .expect("turn usage row exists")
}

#[tokio::test]
async fn clearing_a_display_name_custom_price_targets_canonical_base_only() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-clear-display-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();

    upsert_local_custom_price_sqlx(
        pool,
        NEON_BASE,
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 12.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 24.0,
            output_per_million: 24.0,
        },
    )
    .await
    .expect("seed canonical custom");
    upsert_local_custom_price_sqlx(
        pool,
        "Gemini 4 Neon (High)",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 1.5,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 6.0,
            output_per_million: 6.0,
        },
    )
    .await
    .expect("seed display-name custom");

    service
        .clear_model_custom_price("Gemini 4 Neon (High)".to_string())
        .await
        .expect("clear via display name");

    let canonical = get_local_model_pricing_sqlx(pool, NEON_BASE)
        .await
        .expect("read canonical row")
        .expect("canonical exists");
    assert!(
        !canonical.has_custom_price(),
        "canonical base must be cleared"
    );

    let display = get_local_model_pricing_sqlx(pool, "Gemini 4 Neon (High)")
        .await
        .expect("read display row")
        .expect("display row untouched");
    assert!(display.has_custom_price());
}

#[tokio::test(flavor = "multi_thread")]
async fn model_tags_lifecycle_base_sharing_and_guardrails() {
    use crate::pricing::model_tags::{ModelTagTone, ModelTagUpsertInputDto};

    let service = temp_service().await;
    let pool = service.db.pool();
    let _tenant = "default";

    // 1. 标签 CRUD + 重排 + 重名校验
    let created = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: " 规划 ".to_string(),
            color_tone: ModelTagTone::Primary,
        })
        .await
        .expect("create plan tag");
    assert_eq!(created.len(), 1);
    let plan_id = created[0].id.clone();

    let created = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: "执行".to_string(),
            color_tone: ModelTagTone::Neutral,
        })
        .await
        .expect("create exec tag");
    assert_eq!(created.len(), 2);
    let exec_id = created[1].id.clone();

    // 忽略大小写重名拒绝
    let dup_err = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: "规划".to_string(),
            color_tone: ModelTagTone::Create,
        })
        .await
        .expect_err("duplicate tag name rejected");
    assert!(matches!(dup_err, AppError::Validation(_)));

    // 编辑标签
    let edited = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: Some(exec_id.clone()),
            name: "主力执行".to_string(),
            color_tone: ModelTagTone::Update,
        })
        .await
        .expect("edit tag");
    assert_eq!(edited[1].name, "主力执行");
    assert_eq!(edited[1].color_tone, ModelTagTone::Update);

    // 重排：exec 在前，plan 在后
    let reordered = service
        .reorder_model_tags(vec![exec_id.clone(), plan_id.clone()])
        .await
        .expect("reorder tags");
    assert_eq!(reordered[0].id, exec_id);
    assert_eq!(reordered[1].id, plan_id);

    // 校验缺失 ID 拒绝重排
    let bad_reorder = service
        .reorder_model_tags(vec![exec_id.clone()])
        .await
        .expect_err("partial reorder rejected");
    assert!(matches!(bad_reorder, AppError::Validation(_)));

    // 2. 无 usage_json 轮次 + 网页轮次均进入本地模型目录；多拼写共享同一规范底座标签
    let (obs_canon, obs_head) = ensure_pricing_session(
        pool,
        ConversationRecordKind::Session,
        "s-obs",
        "pricing-src",
        "s-obs",
    )
    .await;
    for (idx, model) in [
        (0, "Gemini 4 Neon (High)"),
        (1, "gemini-4-neon-xhigh"),
        (2, "bad \"dirty\" {model}"),
    ] {
        crate::test_support::seed_three_tier_turn_sqlx(
            pool,
            &crate::test_support::SeedTurnRow {
                kind: ConversationRecordKind::Session,
                session_id: obs_head,
                canonical_session_id: &obs_canon,
                turn_index: idx,
                prompt: "q",
                started_at: "2026-11-15T00:00:00Z",
                imported_at: "2026-11-15T00:00:00Z",
                model: Some(model),
                ..Default::default()
            },
        )
        .await
        .expect("seed turns without usage");
    }

    let (wobs_canon, wobs_head) = ensure_pricing_session(
        pool,
        ConversationRecordKind::Web,
        "w-obs",
        "pricing-web-src",
        "w-obs",
    )
    .await;
    crate::test_support::seed_three_tier_turn_sqlx(
        pool,
        &crate::test_support::SeedTurnRow {
            kind: ConversationRecordKind::Web,
            session_id: wobs_head,
            canonical_session_id: &wobs_canon,
            turn_index: 0,
            prompt: "wq",
            started_at: "2026-11-15T00:00:00Z",
            imported_at: "2026-11-15T00:00:00Z",
            model: Some("claude-3-5-sonnet"),
            ..Default::default()
        },
    )
    .await
    .expect("seed web turn");

    // 对变体打标，写入规范底座 gemini-4-neon，且严格按词典顺序排序
    service
        .set_model_tags(
            "Gemini 4 Neon (High)".to_string(),
            vec![plan_id.clone(), exec_id.clone()],
        )
        .await
        .expect("set tags via display variant");

    // 脏文本与已忽略模型不能打标
    let dirty_err = service
        .set_model_tags("bad \"dirty\" {model}".to_string(), vec![plan_id.clone()])
        .await
        .expect_err("dirty model rejected");
    assert!(matches!(dirty_err, AppError::Validation(_)));

    service
        .set_model_pricing_ignored("claude-3-5-sonnet".to_string(), None, true)
        .await
        .expect("ignore claude");
    let ignored_err = service
        .set_model_tags("claude-3-5-sonnet".to_string(), vec![plan_id.clone()])
        .await
        .expect_err("ignored model rejected");
    assert!(matches!(ignored_err, AppError::Validation(_)));

    // 给有标签的孤儿底座打标（无任何 raw 模型指向），仍保持可见且 price_locked = false
    service
        .set_model_tags("orphan-tagged-base".to_string(), vec![plan_id.clone()])
        .await
        .expect("tag orphan base");

    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("load catalog");
    assert_eq!(catalog.model_tags.len(), 2);

    let neon_high = entry_for(&catalog, "Gemini 4 Neon (High)");
    let neon_xhigh = entry_for(&catalog, "gemini-4-neon-xhigh");
    // 严格按词典重排后的顺序 [exec_id, plan_id]
    assert_eq!(neon_high.tag_ids, vec![exec_id.clone(), plan_id.clone()]);
    assert_eq!(neon_xhigh.tag_ids, vec![exec_id.clone(), plan_id.clone()]);

    let claude_entry = entry_for(&catalog, "claude-3-5-sonnet");
    assert!(claude_entry.is_ignored);
    assert!(claude_entry.tag_ids.is_empty());

    // 先给 claude-3-5-sonnet 打标再将其忽略，目录中仍只有 1 条已忽略行且不会生成重复孤儿行
    service
        .set_model_pricing_ignored("claude-3-5-sonnet".to_string(), None, false)
        .await
        .expect("unignore claude");
    service
        .set_model_tags("claude-3-5-sonnet".to_string(), vec![plan_id.clone()])
        .await
        .expect("tag claude before ignore");
    service
        .set_model_pricing_ignored("claude-3-5-sonnet".to_string(), None, true)
        .await
        .expect("re-ignore claude");
    let catalog_reignored = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after re-ignore");
    assert_eq!(
        catalog_reignored
            .local_models
            .iter()
            .filter(|e| e.raw_model == "claude-3-5-sonnet")
            .count(),
        1,
        "ignoring a previously tagged base must not produce a duplicate orphan row"
    );

    let orphan_entry = entry_for(&catalog, "orphan-tagged-base");
    assert!(!orphan_entry.has_custom_price);
    assert_eq!(orphan_entry.tag_ids, vec![plan_id.clone()]);

    // 删除 exec_id 后，词典与挂载底座都自动清理，且孤儿行仍在（还剩 plan_id）；再删 plan_id 后孤儿无价行从目录消失
    let remaining = service
        .delete_model_tag(exec_id.clone())
        .await
        .expect("delete exec tag");
    assert_eq!(remaining.len(), 1);
    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after first delete");
    assert_eq!(
        entry_for(&catalog, "Gemini 4 Neon (High)").tag_ids,
        vec![plan_id.clone()]
    );
    assert_eq!(
        entry_for(&catalog, "orphan-tagged-base").tag_ids,
        vec![plan_id.clone()]
    );

    let remaining = service
        .delete_model_tag(plan_id.clone())
        .await
        .expect("delete plan tag");
    assert!(remaining.is_empty());
    let catalog = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after second delete");
    assert!(
        catalog
            .local_models
            .iter()
            .all(|e| e.raw_model != "orphan-tagged-base"),
        "orphan row with no price and no tags must disappear from catalog"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn dual_entity_views_separate_raw_bindings_from_deduped_bases_and_orphans() {
    use crate::pricing::model_tags::{ModelTagTone, ModelTagUpsertInputDto};

    let service = temp_service().await;
    seed_neon_aliases(&service).await;
    seed_usage_turn_at(
        &service,
        "turn-dirty",
        10,
        "unknown",
        "dirty \"broken\" {raw}",
    )
    .await;
    seed_usage_turn_at(
        &service,
        "turn-ignored",
        11,
        "anthropic",
        "claude-3-5-sonnet",
    )
    .await;

    // 1. Seed API price and custom price for gemini-4-neon.
    upsert_local_api_price_sqlx(
        service.db.pool(),
        NEON_BASE,
        &LocalApiPrice {
            provider: "acme".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(NEON_REFERENCE_INPUT_USD),
            cache_read_per_million: Some(0.0),
            cache_write_per_million: Some(0.0),
            reasoning_per_million: Some(0.0),
            output_per_million: Some(NEON_REFERENCE_OUTPUT_USD),
            synced_at: None,
        },
    )
    .await
    .expect("seed neon api");
    upsert_local_custom_price_sqlx(
        service.db.pool(),
        NEON_BASE,
        &LocalCustomPrice {
            currency: "USD".to_string(),
            input_per_million: NEON_REFERENCE_INPUT_USD,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: NEON_REFERENCE_OUTPUT_USD,
            output_per_million: NEON_REFERENCE_OUTPUT_USD,
        },
    )
    .await
    .expect("seed neon custom");

    // Seed an orphan custom base and ignore claude-3-5-sonnet.
    upsert_local_custom_price_sqlx(
        service.db.pool(),
        "orphan-locked-base",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 3.5,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 9.0,
        },
    )
    .await
    .expect("seed orphan custom");
    service
        .set_model_pricing_ignored("claude-3-5-sonnet".to_string(), None, true)
        .await
        .expect("ignore claude");

    // Rebind one raw model to a dated custom target, then lock & tag that target directly by base_model_id.
    seed_usage_turn_at(&service, "turn-proxy", 12, "openai", "proxy-sonnet-alias").await;
    service
        .rebind_model_pricing_alias(
            "proxy-sonnet-alias".to_string(),
            Some("custom-rebind-20260501".to_string()),
        )
        .await
        .expect("rebind alias");

    let tag_def = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: "核心".to_string(),
            color_tone: ModelTagTone::Primary,
        })
        .await
        .expect("create tag");
    let tag_id = tag_def[0].id.clone();

    service
        .save_model_price_entry(ModelPriceEntryDto {
            provider: "openai".to_string(),
            model_patterns: vec!["custom-rebind-20260501".to_string()],
            currency: "CNY".to_string(),
            input_per_million: 12.0,
            cache_read_per_million: 1.0,
            cache_write_per_million: 0.0,
            output_per_million: 48.0,
            reasoning_per_million: 0.0,
            raw_currency: None,
            raw_input_per_million: None,
            raw_output_per_million: None,
            raw_model: String::new(),
            matched_model_id: Some("custom-rebind-20260501".to_string()),
            match_source: "user_override".to_string(),
            has_custom_price: true,
            is_ignored: false,
            is_manual_rebind: false,
            tag_ids: Vec::new(),
        })
        .await
        .expect("save direct base price");

    service
        .set_model_tags("custom-rebind-20260501".to_string(), vec![tag_id.clone()])
        .await
        .expect("tag active rebind target directly");

    let status = service.get_model_pricing_status().await.expect("status");
    let catalog = service.get_model_pricing_catalog().await.expect("catalog");

    assert_eq!(status.raw_models_count, catalog.raw_models.len());
    assert_eq!(status.base_models_count, catalog.base_models.len());
    assert_eq!(status.local_models_count, catalog.local_models.len());

    // raw_models must contain all 7 real raw spellings and zero orphan bases.
    assert_eq!(catalog.raw_models.len(), 7);
    assert!(catalog
        .raw_models
        .iter()
        .all(|raw| raw.raw_model != "orphan-locked-base"));

    // Locking NEON_BASE must NEVER overwrite raw_models match_source with "user_override".
    for alias in NEON_ALIASES {
        let raw_entry = catalog
            .raw_models
            .iter()
            .find(|entry| entry.raw_model == alias)
            .expect("neon raw entry");
        assert_eq!(raw_entry.matched_model_id.as_deref(), Some(NEON_BASE));
        assert_eq!(raw_entry.match_source, "auto_matched");
    }

    let proxy_raw = catalog
        .raw_models
        .iter()
        .find(|entry| entry.raw_model == "proxy-sonnet-alias")
        .expect("proxy raw entry");
    assert_eq!(proxy_raw.match_source, "manual_rebind");
    assert!(proxy_raw.is_manual_rebind);

    let ignored_raw = catalog
        .raw_models
        .iter()
        .find(|entry| entry.raw_model == "claude-3-5-sonnet")
        .expect("ignored raw entry");
    assert_eq!(ignored_raw.match_source, "ignored");
    assert!(ignored_raw.is_ignored);

    let dirty_raw = catalog
        .raw_models
        .iter()
        .find(|entry| entry.raw_model == "dirty \"broken\" {raw}")
        .expect("dirty raw entry");
    assert_eq!(dirty_raw.match_source, "unmatched");
    assert_eq!(dirty_raw.matched_model_id, None);

    // base_models must deduplicate NEON_ALIASES into 1 row, retain orphan-locked-base with empty raw_models,
    // retain custom-rebind-20260501 with its tag & override price, and omit ignored claude-3-5-sonnet.
    assert_eq!(catalog.base_models.len(), 3);
    assert!(catalog
        .base_models
        .iter()
        .all(|base| base.base_model_id != "claude-3-5-sonnet"));

    let neon_base = catalog
        .base_models
        .iter()
        .find(|base| base.base_model_id == NEON_BASE)
        .expect("deduped neon base");
    assert!(neon_base.has_custom_price);
    assert!(neon_base.has_api_price);
    assert_eq!(neon_base.raw_models.len(), 4);

    let orphan_base = catalog
        .base_models
        .iter()
        .find(|base| base.base_model_id == "orphan-locked-base")
        .expect("orphan base");
    assert!(orphan_base.raw_models.is_empty());
    assert!(orphan_base.has_custom_price);

    let custom_base = catalog
        .base_models
        .iter()
        .find(|base| base.base_model_id == "custom-rebind-20260501")
        .expect("custom rebind base");
    assert!(custom_base.has_custom_price);
    assert_eq!(custom_base.input_per_million, 12.0);
    assert_eq!(custom_base.tag_ids, vec![tag_id]);
    assert_eq!(
        custom_base.raw_models,
        vec!["proxy-sonnet-alias".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rebound_raw_model_with_legacy_locked_pricing_does_not_resurrect_as_orphan_base() {
    let service = temp_service().await;
    let pool = service.db.pool();
    let _tenant = "default";

    seed_usage_turn_at(&service, "turn-flash", 0, "google", "flash").await;
    seed_usage_turn_at(
        &service,
        "turn-gemini-38",
        1,
        "google",
        "Gemini 3.8 Flash (High)",
    )
    .await;

    upsert_local_custom_price_sqlx(
        pool,
        "flash",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 0.08,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 0.33,
        },
    )
    .await
    .expect("seed legacy flash custom");

    upsert_local_custom_price_sqlx(
        pool,
        "gemini-3.8-flash",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 0.48,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 2.37,
        },
    )
    .await
    .expect("seed gemini-3.8-flash custom");

    let (_, handle) = service
        .rebind_model_pricing_alias_with_fetcher(
            "flash".to_string(),
            Some("gemini-3.8-flash".to_string()),
            |rate: f64| {
                (
                    rate,
                    outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
                )
            },
        )
        .await
        .expect("rebind flash -> gemini-3.8-flash");
    if let Some(handle) = handle {
        handle
            .wait_until_finished(service.runtime.task_runtime())
            .await
            .expect("rebind task finished");
    }

    let catalog = service.get_model_pricing_catalog().await.expect("catalog");
    let raw_flash = catalog
        .raw_models
        .iter()
        .find(|entry| entry.raw_model == "flash")
        .expect("raw flash entry");
    assert_eq!(
        raw_flash.matched_model_id.as_deref(),
        Some("gemini-3.8-flash")
    );
    assert!(raw_flash.is_manual_rebind);

    assert!(
        catalog
            .base_models
            .iter()
            .all(|base| base.base_model_id != "flash"),
        "rebound raw model must not resurrect legacy locked row as an orphan base: {:?}",
        catalog.base_models
    );
    assert!(
        catalog
            .local_models
            .iter()
            .filter(|entry| entry.raw_model == "flash")
            .all(|entry| entry.matched_model_id.as_deref() == Some("gemini-3.8-flash")),
        "local_models must not append a duplicate orphan row for flash"
    );

    let target_base = catalog
        .base_models
        .iter()
        .find(|base| base.base_model_id == "gemini-3.8-flash")
        .expect("gemini-3.8-flash base");
    assert!(target_base.raw_models.iter().any(|raw| raw == "flash"));
    assert!(target_base
        .raw_models
        .iter()
        .any(|raw| raw == "Gemini 3.8 Flash (High)"));

    // Reverting rebind restores flash back into base_models with its preserved locked snapshot.
    service
        .rebind_model_pricing_alias_with_fetcher("flash".to_string(), None, |rate: f64| {
            (
                rate,
                outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
            )
        })
        .await
        .expect("revert flash rebind");

    let reverted = service
        .get_model_pricing_catalog()
        .await
        .expect("catalog after revert");
    let restored_flash = reverted
        .base_models
        .iter()
        .find(|base| base.base_model_id == "flash")
        .expect("flash base restored on cancel rebind");
    assert!(restored_flash.has_custom_price);
    assert_eq!(restored_flash.input_per_million, 0.08);
    assert_eq!(restored_flash.output_per_million, 0.33);
}

#[tokio::test(flavor = "multi_thread")]
async fn clearing_and_tagging_self_canonical_base_never_redirects_through_same_name_rebind() {
    use crate::pricing::model_tags::{ModelTagTone, ModelTagUpsertInputDto};

    let service = temp_service().await;
    let pool = service.db.pool();

    seed_usage_turn_at(&service, "turn-4o-raw", 0, "openai", "gpt-4o").await;
    seed_usage_turn_at(
        &service,
        "turn-4o-dated",
        1,
        "openai",
        "openai/gpt-4o-2024-08-06",
    )
    .await;
    seed_usage_turn_at(&service, "turn-41", 2, "openai", "gpt-4.1").await;

    upsert_local_custom_price_sqlx(
        pool,
        "gpt-4o",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 18.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 72.0,
        },
    )
    .await
    .expect("seed gpt-4o custom");
    upsert_local_custom_price_sqlx(
        pool,
        "gpt-4.1",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 14.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 56.0,
        },
    )
    .await
    .expect("seed gpt-4.1 custom");

    let (_, handle) = service
        .rebind_model_pricing_alias_with_fetcher(
            "gpt-4o".to_string(),
            Some("gpt-4.1".to_string()),
            |rate: f64| {
                (
                    rate,
                    outcome(PricingSourceChannel::Bundled, Vec::new(), rate, true),
                )
            },
        )
        .await
        .expect("rebind raw gpt-4o -> gpt-4.1");
    if let Some(handle) = handle {
        handle
            .wait_until_finished(service.runtime.task_runtime())
            .await
            .expect("rebind task finished");
    }

    service
        .clear_model_custom_price("gpt-4o".to_string())
        .await
        .expect("clear gpt-4o");

    let gpt4o_row = get_local_model_pricing_sqlx(pool, "gpt-4o")
        .await
        .expect("read gpt-4o")
        .expect("gpt-4o row exists");
    let gpt41_row = get_local_model_pricing_sqlx(pool, "gpt-4.1")
        .await
        .expect("read gpt-4.1")
        .expect("gpt-4.1 row exists");
    assert!(
        !gpt4o_row.has_custom_price(),
        "gpt-4o itself must be cleared"
    );
    assert!(
        gpt41_row.has_custom_price(),
        "rebind target gpt-4.1 must keep its custom price"
    );

    let created = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: "核心".to_string(),
            color_tone: ModelTagTone::Primary,
        })
        .await
        .expect("create tag");
    let tag_id = created[0].id.clone();

    service
        .set_model_tags("gpt-4o".to_string(), vec![tag_id.clone()])
        .await
        .expect("tag gpt-4o");
    let gpt4o_after_tag = get_local_model_pricing_sqlx(pool, "gpt-4o")
        .await
        .expect("read gpt-4o after tag")
        .expect("gpt-4o row");
    let gpt41_after_tag = get_local_model_pricing_sqlx(pool, "gpt-4.1")
        .await
        .expect("read gpt-4.1 after tag")
        .expect("gpt-4.1 row");
    assert_eq!(gpt4o_after_tag.tag_ids, vec![tag_id]);
    assert!(
        gpt41_after_tag.tag_ids.is_empty(),
        "gpt-4.1 must not receive gpt-4o tags"
    );

    service
        .clear_model_custom_price("GPT-4.1".to_string())
        .await
        .expect("clear active rebind target case-insensitively");
    let gpt41_cleared = get_local_model_pricing_sqlx(pool, "gpt-4.1")
        .await
        .expect("read gpt-4.1 cleared")
        .expect("gpt-4.1 row");
    assert!(
        !gpt41_cleared.has_custom_price(),
        "active rebind target must clear via case-insensitive match"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lazy_lookup_still_fetches_api_price_when_custom_exists_and_canonicalizes_dated_keys() {
    let service = temp_service().await;
    let pool = service.db.pool();

    upsert_local_custom_price_sqlx(
        pool,
        "novel-custom-first",
        &LocalCustomPrice {
            currency: "CNY".to_string(),
            input_per_million: 5.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 10.0,
            output_per_million: 10.0,
        },
    )
    .await
    .expect("seed custom only");

    let written = service
        .ensure_models_priced_with_fetcher(
            &[("acme".to_string(), "novel-custom-first".to_string())],
            move |rate: f64| {
                (
                    rate,
                    outcome(
                        PricingSourceChannel::LiteLlm,
                        vec![reference_entry("novel-custom-first-20260501", 2.0, 8.0)],
                        rate,
                        false,
                    ),
                )
            },
        )
        .await
        .expect("lazy fetch");
    assert_eq!(written, 1);

    let rows = load_local_model_pricing_sqlx(pool).await.unwrap();
    assert_eq!(rows.len(), 1, "dated remote key must not duplicate row");
    let row = &rows[0];
    assert_eq!(row.base_model_id, "novel-custom-first");
    assert_eq!(row.api_raw_input_per_million, Some(2.0));
    assert_eq!(row.custom_input_per_million, Some(5.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn user_pricing_writes_and_rebind_lookup_bump_conversations_revision() {
    use crate::pricing::model_tags::{ModelTagTone, ModelTagUpsertInputDto};
    use asset_core::contracts::StateDomain;
    use asset_core::db::load_state_revisions_sqlx;

    let service = temp_service().await;
    let pool = service.db.pool();

    let rev = || async {
        load_state_revisions_sqlx(pool)
            .await
            .unwrap()
            .revision(StateDomain::Conversations)
    };

    let r0 = rev().await;
    service.set_model_pricing_exchange_rate(7.5).await.unwrap();
    let r1 = rev().await;
    assert!(r1 > r0, "exchange rate must bump Conversations");

    let (_, handle) = service
        .rebind_model_pricing_alias_with_fetcher(
            "alias-rev-test".to_string(),
            Some("target-rev-base".to_string()),
            |rate: f64| {
                (
                    rate,
                    outcome(
                        PricingSourceChannel::LiteLlm,
                        vec![reference_entry("target-rev-base", 2.0, 8.0)],
                        rate,
                        false,
                    ),
                )
            },
        )
        .await
        .unwrap();
    let r2 = rev().await;
    assert!(r2 > r1, "rebind write must bump Conversations");
    handle
        .unwrap()
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .unwrap();
    let r3 = rev().await;
    assert!(
        r3 > r2,
        "async rebind lookup count>0 must bump Conversations"
    );

    let tags = service
        .upsert_model_tag(ModelTagUpsertInputDto {
            id: None,
            name: "RevTag".to_string(),
            color_tone: ModelTagTone::Primary,
        })
        .await
        .unwrap();
    let r4 = rev().await;
    assert!(r4 > r3, "upsert_model_tag must bump Conversations");

    service
        .set_model_tags("target-rev-base".to_string(), vec![tags[0].id.clone()])
        .await
        .unwrap();
    let r5 = rev().await;
    assert!(r5 > r4, "set_model_tags must bump Conversations");

    service.delete_model_tag(tags[0].id.clone()).await.unwrap();
    let r6 = rev().await;
    assert!(r6 > r5, "delete_model_tag must bump Conversations");

    let fill = service.fill_missing_custom_prices_from_api().await.unwrap();
    assert_eq!(fill.filled_count, 1);
    let r7 = rev().await;
    assert!(r7 > r6, "fill_missing must bump Conversations");

    service
        .clear_model_custom_price("target-rev-base".to_string())
        .await
        .unwrap();
    let r8 = rev().await;
    assert!(r8 > r7, "clear_custom must bump Conversations");
}
