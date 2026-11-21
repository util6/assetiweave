use super::*;
use crate::backend::application::system::{TaskListParams, TaskView};
use crate::backend::domain::conversations::pricing::RemoteReferenceEntry;
use crate::backend::infrastructure::conversations::pricing_cache::PricingCache;
use crate::backend::infrastructure::conversations::pricing_fetcher::{
    PricingSourceChannel, TieredFetchOutcome,
};
use crate::backend::infrastructure::tasks::{stages, TaskState};
use crate::backend::store::conversations::local_pricing_repo::{
    load_local_model_pricing_sqlx, upsert_local_ref_price_sqlx, LocalReferencePrice,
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
    assert_eq!(result["recalculatedEventsCount"].as_u64(), Some(0));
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
