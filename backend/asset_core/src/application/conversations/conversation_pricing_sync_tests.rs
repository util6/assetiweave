use super::*;
use crate::backend::application::system::{TaskListParams, TaskView};
use crate::backend::domain::conversations::pricing::RemoteReferenceEntry;
use crate::backend::infrastructure::conversations::pricing_cache::PricingCache;
use crate::backend::infrastructure::conversations::pricing_fetcher::{
    PricingSourceChannel, TieredFetchOutcome,
};
use crate::backend::infrastructure::tasks::{stages, TaskState};
use crate::backend::store::conversations::local_model_binding_repo::{
    upsert_local_model_binding_sqlx, LocalBindingAction,
};
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, upsert_local_ref_price_sqlx,
    LocalReferencePrice,
};
use crate::backend::store::conversations::pricing_repo::{
    get_pricing_metadata_sqlx, set_pricing_metadata_sqlx,
};

fn list_visible(service: &AppService) -> Vec<TaskView> {
    service
        .list_public_tasks(TaskListParams {
            tenant_id: None,
            all_tenants: None,
            active_only: None,
        })
        .expect("list public tasks")
}

fn reference_entry(base: &str, input: f64, output: f64) -> RemoteReferenceEntry {
    RemoteReferenceEntry {
        base_model_id: base.to_string(),
        provider: "openai".to_string(),
        raw_currency: "USD".to_string(),
        raw_input_per_million: input,
        raw_output_per_million: output,
        ..Default::default()
    }
}

#[tokio::test]
async fn online_sync_skips_dirty_and_ignored_targets() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-targets-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = service.tenant_id();

    let dirty = "https://relay.example/v1/models/custom";
    let ignored = "private-relay-model";

    for (index, model) in [dirty, ignored].into_iter().enumerate() {
        sqlx::query(
            "INSERT INTO conversation_turns (tenant_id, id, session_id, turn_index, prompt, \
                started_at, imported_at, model, usage_json) \
             VALUES (?1, ?2, 'sync-session', ?3, 'q', '2026-11-15T00:00:00Z', \
                '2026-11-15T00:00:00Z', ?4, ?5)",
        )
        .bind(tenant)
        .bind(format!("sync-turn-{index}"))
        .bind(index as i64)
        .bind(model)
        .bind(r#"{"in":1000,"p":"vendor"}"#)
        .execute(pool)
        .await
        .expect("seed usage row");
    }

    upsert_local_model_binding_sqlx(
        pool,
        tenant,
        ignored,
        "vendor",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore binding");

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, move |_rate: f64| {
            (
                7.31,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::LiteLlm,
                    entries: vec![
                        reference_entry(dirty, 1.0, 2.0),
                        reference_entry(ignored, 1.0, 2.0),
                    ],
                    rate: 7.31,
                    catalog_version: "litellm-test-targets".to_string(),
                    downgraded: false,
                    warning: None,
                },
            )
        })
        .expect("start pricing sync pipeline");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("pricing sync snapshot");

    assert!(
        get_local_model_pricing_sqlx(pool, tenant, dirty)
            .await
            .expect("load dirty")
            .is_none(),
        "dirty model names must never be written into local_model_pricing"
    );
    assert!(
        get_local_model_pricing_sqlx(pool, tenant, ignored)
            .await
            .expect("load ignored")
            .is_none(),
        "ignore-bound models must not be refreshed into local_model_pricing"
    );
}

#[tokio::test]
async fn downgraded_sync_does_not_advance_synced_timestamps() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-downgraded-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = service.tenant_id();

    upsert_local_ref_price_sqlx(
        pool,
        tenant,
        "gpt-4o",
        &LocalReferencePrice {
            provider: "openai".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(2.0),
            output_per_million: Some(8.0),
            synced_at: Some("2026-01-01T00:00:00Z".to_string()),
            ..Default::default()
        },
    )
    .await
    .expect("seed local ref");
    set_pricing_metadata_sqlx(pool, tenant, "last_synced_at", "2026-01-01T00:00:00Z")
        .await
        .expect("seed last_synced_at");

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, |_rate: f64| {
            (
                7.2,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::Bundled,
                    entries: Vec::new(),
                    rate: 7.2,
                    catalog_version: "bundled".to_string(),
                    downgraded: true,
                    warning: Some("远端渠道均不可达".to_string()),
                },
            )
        })
        .expect("start downgraded sync");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("downgraded sync snapshot");

    let row = get_local_model_pricing_sqlx(pool, tenant, "gpt-4o")
        .await
        .expect("load local ref")
        .expect("row");
    assert_eq!(
        row.ref_synced_at.as_deref(),
        Some("2026-01-01T00:00:00Z"),
        "a downgraded sync must not stamp ref_synced_at"
    );
    assert_eq!(row.ref_raw_input_per_million, Some(2.0));
    let last = get_pricing_metadata_sqlx(pool, tenant, "last_synced_at")
        .await
        .expect("load metadata");
    assert_eq!(
        last.as_deref(),
        Some("2026-01-01T00:00:00Z"),
        "a downgraded sync must not lie about last_synced_at"
    );
    assert!(
        PricingCache::for_db_path(&service.db_path)
            .load()
            .fetched_at()
            .is_some(),
        "a downgraded sync must still record the attempt for the cooldown"
    );
}

#[tokio::test]
async fn pricing_sync_pipeline_is_two_stages_and_writes_cache() {
    let dir =
        std::env::temp_dir().join(format!("assetiweave-pricing-sync-{}", uuid::Uuid::new_v4()));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");

    // Seed a used model so the sync refreshes its reference price.
    upsert_local_ref_price_sqlx(
        service.db.pool(),
        service.tenant_id(),
        "gpt-4o",
        &LocalReferencePrice {
            provider: "openai".to_string(),
            source_channel: Some("bundled".to_string()),
            raw_currency: Some("CNY".to_string()),
            input_per_million: Some(1.0),
            output_per_million: Some(1.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed local ref");

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, |_cached_rate: f64| {
            (
                7.31,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::LiteLlm,
                    entries: vec![reference_entry("gpt-4o", 2.5, 10.0)],
                    rate: 7.31,
                    catalog_version: "litellm-test-1".to_string(),
                    downgraded: false,
                    warning: None,
                },
            )
        })
        .expect("start pricing sync pipeline");

    let visible = list_visible(&service);
    let running = visible
        .iter()
        .find(|task| task.id == handle.task_id())
        .expect("pricing sync task must be visible");
    assert!(running.capabilities.cancellable);

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("pricing sync snapshot");
    assert_eq!(snapshot.state, TaskState::Succeeded);

    let stage_ids: Vec<&str> = snapshot.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        stage_ids,
        vec![stages::FETCH_PRICING, stages::PERSIST_CATALOG],
        "the recalculation stage must be gone"
    );

    let view = list_visible(&service)
        .into_iter()
        .find(|task| task.id == handle.task_id())
        .expect("finished task visible");
    let result = view.result.as_ref().expect("sync result projected");
    assert_eq!(result["channelUsed"].as_str(), Some("litellm"));
    assert_eq!(result["modelsCount"].as_u64(), Some(1));
    assert_eq!(result["exchangeRate"].as_f64(), Some(7.31));

    // Cache file holds the full raw-currency catalog.
    let cache = PricingCache::for_db_path(&service.db_path);
    let loaded = cache.load();
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0].base_model_id, "gpt-4o");
    assert!(loaded.fetched_at().is_some());

    // Reference price refreshed, in original currency.
    let rows = load_local_model_pricing_sqlx(service.db.pool(), service.tenant_id())
        .await
        .expect("load local rows");
    let row = rows
        .iter()
        .find(|r| r.base_model_id == "gpt-4o")
        .expect("gpt-4o row");
    assert_eq!(row.ref_raw_currency.as_deref(), Some("USD"));
    assert_eq!(row.ref_raw_input_per_million, Some(2.5));
    assert_eq!(row.ref_raw_output_per_million, Some(10.0));
    assert!(!row.price_locked, "sync must not lock anything");
}
