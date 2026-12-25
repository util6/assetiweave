use crate::model::ConversationRecordKind;
use crate::pricing::local_model_binding_repo::{
    load_local_model_bindings_sqlx, upsert_local_model_binding_sqlx, LocalBindingAction,
};
use crate::pricing::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, upsert_local_api_price_sqlx,
    LocalApiPrice,
};
use crate::pricing::pricing::RemoteReferenceEntry;
use crate::pricing::pricing_cache::PricingCache;
use crate::pricing::pricing_fetcher::{PricingSourceChannel, TieredFetchOutcome};
use crate::pricing::pricing_repo::{get_pricing_metadata_sqlx, set_pricing_metadata_sqlx};
use crate::test_harness::AppService;
use asset_core::tasks::{stages, TaskState};
use asset_core::tasks::{TaskListParams, TaskView};

fn list_visible(service: &AppService) -> Vec<TaskView> {
    service
        .list_public_tasks(TaskListParams { active_only: None })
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

async fn ensure_session_for_turn(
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
    .expect("check session exists");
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
        .expect("seed parent session");
    }
    (canonical, head)
}

/// Seeds one usage-bearing turn; the ledger calibration observes these rows.
async fn seed_usage_turn(
    pool: &sqlx::SqlitePool,
    _tenant: &str,
    session_id: &str,
    _turn_id: &str,
    model: &str,
    provider: &str,
) {
    let (canonical, head) = ensure_session_for_turn(
        pool,
        ConversationRecordKind::Session,
        session_id,
        "pricing-src",
        session_id,
    )
    .await;
    crate::test_support::seed_three_tier_turn_sqlx(
        pool,
        &crate::test_support::SeedTurnRow {
            kind: ConversationRecordKind::Session,
            session_id: head,
            canonical_session_id: &canonical,
            turn_index: 0,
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
    .expect("seed usage row");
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
    let _tenant = "default";

    let dirty = "https://relay.example/v1/models/custom";
    let ignored = "private-relay-model";

    let (sync_canon, sync_head) = ensure_session_for_turn(
        pool,
        ConversationRecordKind::Session,
        "sync-session",
        "pricing-src",
        "sync-session",
    )
    .await;
    for (index, model) in [dirty, ignored].into_iter().enumerate() {
        crate::test_support::seed_three_tier_turn_sqlx(
            pool,
            &crate::test_support::SeedTurnRow {
                kind: ConversationRecordKind::Session,
                session_id: sync_head,
                canonical_session_id: &sync_canon,
                turn_index: index as i64,
                prompt: "q",
                started_at: "2026-11-15T00:00:00Z",
                imported_at: "2026-11-15T00:00:00Z",
                model: Some(model),
                usage: crate::pricing::usage::TurnUsage::decode_json(r#"{"in":1000,"p":"vendor"}"#),
                ..Default::default()
            },
        )
        .await
        .expect("seed usage row");
    }

    upsert_local_model_binding_sqlx(pool, ignored, "vendor", LocalBindingAction::Ignore, None)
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
        get_local_model_pricing_sqlx(pool, dirty)
            .await
            .expect("load dirty")
            .is_none(),
        "dirty model names must never be written into local_model_pricing"
    );
    assert!(
        get_local_model_pricing_sqlx(pool, ignored)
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
    let _tenant = "default";

    upsert_local_api_price_sqlx(
        pool,
        "gpt-4o",
        &LocalApiPrice {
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
    set_pricing_metadata_sqlx(pool, "last_synced_at", "2026-01-01T00:00:00Z")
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

    let row = get_local_model_pricing_sqlx(pool, "gpt-4o")
        .await
        .expect("load local ref")
        .expect("row");
    assert_eq!(
        row.api_synced_at.as_deref(),
        Some("2026-01-01T00:00:00Z"),
        "a downgraded sync must not stamp api_synced_at"
    );
    assert_eq!(row.api_raw_input_per_million, Some(2.0));
    let last = get_pricing_metadata_sqlx(pool, "last_synced_at")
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
    upsert_local_api_price_sqlx(
        service.db.pool(),
        "gpt-4o",
        &LocalApiPrice {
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
    let rows = load_local_model_pricing_sqlx(service.db.pool())
        .await
        .expect("load local rows");
    let row = rows
        .iter()
        .find(|r| r.base_model_id == "gpt-4o")
        .expect("gpt-4o row");
    assert_eq!(row.api_raw_currency.as_deref(), Some("USD"));
    assert_eq!(row.api_raw_input_per_million, Some(2.5));
    assert_eq!(row.api_raw_output_per_million, Some(10.0));
    assert!(!row.has_custom_price(), "sync must not set custom prices");
}

/// 同步开始前先校准台账：展示名行折进规范底座、补齐 auto 行，再用最新远端价刷新。
#[tokio::test]
async fn pricing_sync_calibrates_ledger_and_merges_display_name_before_fetch() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-calibrate-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    upsert_local_api_price_sqlx(
        pool,
        "Gemini 4 Neon (High)",
        &LocalApiPrice {
            provider: "google".to_string(),
            source_channel: Some("legacy".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(1.0),
            output_per_million: Some(2.0),
            synced_at: Some("2026-01-01T00:00:00Z".to_string()),
            ..Default::default()
        },
    )
    .await
    .expect("seed display-name row");
    seed_usage_turn(
        pool,
        tenant,
        "calibrate-session",
        "calibrate-turn",
        "gemini-4-neon-high",
        "google",
    )
    .await;

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, |_rate: f64| {
            (
                7.3,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::LiteLlm,
                    entries: vec![reference_entry("gemini-4-neon", 4.0, 12.0)],
                    rate: 7.3,
                    catalog_version: "litellm-calibrate".to_string(),
                    downgraded: false,
                    warning: None,
                },
            )
        })
        .expect("start pricing sync");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("pricing sync snapshot");

    let rows = load_local_model_pricing_sqlx(pool)
        .await
        .expect("load pricing rows");
    assert!(
        rows.iter()
            .all(|row| row.base_model_id != "Gemini 4 Neon (High)"),
        "display-name row must be folded into its canonical base"
    );
    let canon = rows
        .iter()
        .find(|row| row.base_model_id == "gemini-4-neon")
        .expect("canonical row must exist");
    assert_eq!(
        canon.api_raw_input_per_million,
        Some(4.0),
        "the canonical row must carry the freshly fetched reference"
    );
    assert_eq!(canon.api_raw_output_per_million, Some(12.0));

    let bindings = load_local_model_bindings_sqlx(pool)
        .await
        .expect("load bindings");
    let auto = bindings
        .iter()
        .find(|binding| binding.raw_model_norm == "gemini-4-neon-high")
        .expect("observed raw model must get a ledger row");
    assert_eq!(auto.action, LocalBindingAction::Auto);
    assert_eq!(auto.target_base_model_id.as_deref(), Some("gemini-4-neon"));
}

/// 人工 rebind / ignore 是硬保护：同步与校准都不得改写，也不得补出同 raw 的 auto 行。
#[tokio::test]
async fn pricing_sync_preserves_manual_rebind_and_ignore_rows() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-manual-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    let rebind_raw = "vendor-model-alias-high";
    let ignore_raw = "private-relay-model";
    upsert_local_model_binding_sqlx(
        pool,
        rebind_raw,
        "vendor",
        LocalBindingAction::Rebind,
        Some("my-custom-base"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(pool, ignore_raw, "vendor", LocalBindingAction::Ignore, None)
        .await
        .expect("seed ignore");
    seed_usage_turn(
        pool,
        tenant,
        "manual-session",
        "rebind-turn",
        rebind_raw,
        "vendor",
    )
    .await;
    seed_usage_turn(
        pool,
        tenant,
        "manual-session-ignore",
        "ignore-turn",
        ignore_raw,
        "vendor",
    )
    .await;

    let before = load_local_model_bindings_sqlx(pool)
        .await
        .expect("load bindings before");

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, |_rate: f64| {
            (
                7.2,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::LiteLlm,
                    entries: vec![
                        reference_entry(rebind_raw, 1.0, 2.0),
                        reference_entry(ignore_raw, 1.0, 2.0),
                    ],
                    rate: 7.2,
                    catalog_version: "litellm-manual".to_string(),
                    downgraded: false,
                    warning: None,
                },
            )
        })
        .expect("start pricing sync");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("pricing sync snapshot");

    let after = load_local_model_bindings_sqlx(pool)
        .await
        .expect("load bindings after");
    for raw in [rebind_raw, ignore_raw] {
        let old = before
            .iter()
            .find(|binding| binding.raw_model_norm == raw)
            .expect("seeded binding");
        let now = after
            .iter()
            .filter(|binding| binding.raw_model_norm == raw)
            .collect::<Vec<_>>();
        assert_eq!(now.len(), 1, "no duplicate ledger row for {raw}");
        let now = now[0];
        assert_eq!(now.action, old.action, "action of {raw} must not change");
        assert_eq!(
            now.target_base_model_id, old.target_base_model_id,
            "target of {raw} must not change"
        );
        assert_eq!(
            now.created_at, old.created_at,
            "created_at of {raw} must not change"
        );
    }
}

/// 远端键带日期版本戳时，落库键必须收敛回底座，绝不写入带日期的键。
#[tokio::test]
async fn pricing_sync_never_persists_remote_dated_key() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-dated-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    seed_usage_turn(
        pool,
        tenant,
        "dated-session",
        "dated-turn",
        "gemini-4-neon-high",
        "google",
    )
    .await;

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, |_rate: f64| {
            (
                7.3,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::LiteLlm,
                    entries: vec![reference_entry("gemini-4-neon-20250101", 3.0, 9.0)],
                    rate: 7.3,
                    catalog_version: "litellm-dated".to_string(),
                    downgraded: false,
                    warning: None,
                },
            )
        })
        .expect("start pricing sync");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("pricing sync snapshot");

    let rows = load_local_model_pricing_sqlx(pool)
        .await
        .expect("load pricing rows");
    assert!(
        rows.iter()
            .all(|row| !row.base_model_id.contains("20250101")),
        "remote date-versioned keys must never land in local_model_pricing"
    );
    let canon = rows
        .iter()
        .find(|row| row.base_model_id == "gemini-4-neon")
        .expect("canonical base row must exist");
    assert_eq!(canon.api_raw_input_per_million, Some(3.0));
}

/// 会话同步尾声先把新模型落台账再查价；重复调用不重复插入。
#[tokio::test]
async fn conversation_sync_records_auto_bindings_idempotently() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-session-ledger-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    let source_id = "ledger-source";
    let external_id = "ledger-session";
    let session_id = crate::model::stable_id("conversation-session", &[source_id, external_id]);
    seed_usage_turn(
        pool,
        tenant,
        &session_id,
        "ledger-turn",
        "Gemini 4 Neon (High)",
        "google",
    )
    .await;
    // 已有有效底座价，查价阶段不会再触网。
    upsert_local_api_price_sqlx(
        pool,
        "gemini-4-neon",
        &LocalApiPrice {
            provider: "google".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(1.5),
            output_per_million: Some(6.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed canonical price");

    let results = vec![serde_json::json!({
        "source_id": source_id,
        "succeeded_external_ids": [external_id],
    })];
    let _ = service
        .conversations()
        .price_newly_synced_usage_models(&results, None)
        .await;
    let _ = service
        .conversations()
        .price_newly_synced_usage_models(&results, None)
        .await;

    let bindings = load_local_model_bindings_sqlx(pool)
        .await
        .expect("load bindings");
    let rows = bindings
        .iter()
        .filter(|binding| binding.raw_model_norm == "gemini 4 neon (high)")
        .collect::<Vec<_>>();
    assert_eq!(
        rows.len(),
        1,
        "repeat sync must not duplicate the ledger row"
    );
    assert_eq!(rows[0].action, LocalBindingAction::Auto);
    assert_eq!(
        rows[0].target_base_model_id.as_deref(),
        Some("gemini-4-neon")
    );
}

#[tokio::test]
async fn conversation_sync_records_dirty_raw_models_with_null_target() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-dirty-ledger-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    let source_id = "dirty-source";
    let external_id = "dirty-session";
    let session_id = crate::model::stable_id("conversation-session", &[source_id, external_id]);
    let dirty_model = "bad \"model\" {\n}";
    seed_usage_turn(
        pool,
        tenant,
        &session_id,
        "dirty-turn",
        dirty_model,
        "unknown",
    )
    .await;

    let results = vec![serde_json::json!({
        "source_id": source_id,
        "succeeded_external_ids": [external_id],
    })];
    let _ = service
        .conversations()
        .price_newly_synced_usage_models(&results, None)
        .await;

    let bindings = load_local_model_bindings_sqlx(pool)
        .await
        .expect("load bindings");
    let dirty = bindings
        .iter()
        .find(|binding| binding.raw_model == dirty_model)
        .expect("dirty raw name must be visible in the ledger");
    assert_eq!(dirty.action, LocalBindingAction::Auto);
    assert_eq!(
        dirty.target_base_model_id, None,
        "a dirty name cannot be auto-merged, but must still be recorded"
    );

    let rows = load_local_model_pricing_sqlx(pool)
        .await
        .expect("load pricing rows");
    assert!(
        !rows.iter().any(|row| row.base_model_id.contains("bad")),
        "dirty names must never reach local_model_pricing"
    );
}

#[tokio::test]
async fn conversation_sync_prices_the_rebind_target_and_skips_ignored_models() {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-rebind-ledger-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    let source_id = "rebind-source";
    let rebind_external_id = "rebind-session";
    let ignored_external_id = "ignored-session";
    let rebind_session_id =
        crate::model::stable_id("conversation-session", &[source_id, rebind_external_id]);
    let ignored_session_id =
        crate::model::stable_id("conversation-session", &[source_id, ignored_external_id]);
    seed_usage_turn(
        pool,
        tenant,
        &rebind_session_id,
        "rebind-turn",
        "glm5",
        "zhipu",
    )
    .await;
    seed_usage_turn(
        pool,
        tenant,
        &ignored_session_id,
        "ignored-turn",
        "totally-ignored-model",
        "zhipu",
    )
    .await;

    upsert_local_model_binding_sqlx(
        pool,
        "glm5",
        "zhipu",
        LocalBindingAction::Rebind,
        Some("my-custom-base"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(
        pool,
        "totally-ignored-model",
        "zhipu",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore");
    // 改绑目标已有有效底座价：查价阶段不会再触网。
    upsert_local_api_price_sqlx(
        pool,
        "my-custom-base",
        &LocalApiPrice {
            provider: "zhipu".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(2.0),
            output_per_million: Some(8.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed rebind target price");

    let results = vec![serde_json::json!({
        "source_id": source_id,
        "succeeded_external_ids": [rebind_external_id, ignored_external_id],
    })];
    let _ = service
        .conversations()
        .price_newly_synced_usage_models(&results, None)
        .await;

    let rows = load_local_model_pricing_sqlx(pool)
        .await
        .expect("load pricing rows");
    let bases: Vec<&str> = rows.iter().map(|row| row.base_model_id.as_str()).collect();
    assert!(
        bases.contains(&"my-custom-base"),
        "manual rebind target must stay the pricing key, got {bases:?}"
    );
    assert!(
        !bases.contains(&"glm-5"),
        "the canonical base must not bypass a manual rebind, got {bases:?}"
    );
    assert!(
        !bases.iter().any(|base| base.contains("ignored")),
        "ignored raw models must never be priced, got {bases:?}"
    );
}

#[tokio::test]
async fn sync_records_turns_without_usage_and_web_models_in_ledger_without_pricing() {
    use crate::model::ConversationRecordKind;
    use crate::pricing::pricing_cache::{RemoteReferenceCatalog, PRICING_CACHE_SCHEMA_VERSION};

    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-observed-ledger-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();
    let tenant = "default";

    let cache = PricingCache::for_db_path(&service.db_path);
    cache
        .save_atomic(&RemoteReferenceCatalog {
            schema_version: PRICING_CACHE_SCHEMA_VERSION,
            channel: "litellm".to_string(),
            catalog_version: "test-cache".to_string(),
            fetched_at: chrono::Utc::now().to_rfc3339(),
            entries: vec![
                reference_entry("usage-cached-model", 3.0, 12.0),
                reference_entry("unpriced-no-usage-model", 4.0, 16.0),
                reference_entry("web-only-o3-pro", 5.0, 20.0),
            ],
        })
        .expect("seed pricing cache");

    let source_id = "obs-source";
    let session_ext = "obs-session";
    let session_id = crate::model::stable_id("conversation-session", &[source_id, session_ext]);

    // 1. 带 usage_json 的本地轮次（发起定价）+ 不带 usage_json 的本地轮次（入账不查价）
    seed_usage_turn(
        pool,
        tenant,
        &session_id,
        "t-with-usage",
        "usage-cached-model",
        "openai",
    )
    .await;
    let (obs_canon, obs_head) = ensure_session_for_turn(
        pool,
        ConversationRecordKind::Session,
        &session_id,
        "pricing-src",
        &session_id,
    )
    .await;
    crate::test_support::seed_three_tier_turn_sqlx(
        pool,
        &crate::test_support::SeedTurnRow {
            kind: ConversationRecordKind::Session,
            session_id: obs_head,
            canonical_session_id: &obs_canon,
            turn_index: 1,
            prompt: "q",
            started_at: "2026-11-15T00:00:00Z",
            imported_at: "2026-11-15T00:00:00Z",
            model: Some("unpriced-no-usage-model"),
            ..Default::default()
        },
    )
    .await
    .expect("seed no-usage turn");

    // 2. 网页记录轮次（只入账，不触发定价）
    let web_source_id = "web-source";
    let web_ext = "web-session";
    let web_session_id = crate::model::stable_id("web-record-session", &[web_source_id, web_ext]);
    let (web_canon, web_head) = ensure_session_for_turn(
        pool,
        ConversationRecordKind::Web,
        &web_session_id,
        web_source_id,
        web_ext,
    )
    .await;
    crate::test_support::seed_three_tier_turn_sqlx(
        pool,
        &crate::test_support::SeedTurnRow {
            kind: ConversationRecordKind::Web,
            session_id: web_head,
            canonical_session_id: &web_canon,
            turn_index: 0,
            prompt: "wq",
            started_at: "2026-11-15T00:00:00Z",
            imported_at: "2026-11-15T00:00:00Z",
            model: Some("web-only-o3-pro"),
            ..Default::default()
        },
    )
    .await
    .expect("seed web turn");

    let session_results = vec![serde_json::json!({
        "source_id": source_id,
        "succeeded_external_ids": [session_ext],
    })];
    let session_priced = service
        .conversations()
        .price_newly_synced_usage_models(&session_results, Some(ConversationRecordKind::Session))
        .await;
    assert_eq!(
        session_priced, 1,
        "only the usage-bearing model may be priced"
    );

    let web_results = vec![serde_json::json!({
        "source_id": web_source_id,
        "succeeded_external_ids": [web_ext],
    })];
    let web_priced = service
        .conversations()
        .price_newly_synced_usage_models(&web_results, Some(ConversationRecordKind::Web))
        .await;
    assert_eq!(web_priced, 0, "web sync must never trigger pricing lookup");

    let bindings = load_local_model_bindings_sqlx(pool)
        .await
        .expect("load bindings");
    let norms: Vec<&str> = bindings.iter().map(|b| b.raw_model_norm.as_str()).collect();
    assert!(norms.contains(&"usage-cached-model"));
    assert!(norms.contains(&"unpriced-no-usage-model"));
    assert!(norms.contains(&"web-only-o3-pro"));

    let pricing_rows = load_local_model_pricing_sqlx(pool)
        .await
        .expect("load pricing rows");
    assert_eq!(pricing_rows.len(), 1);
    assert_eq!(pricing_rows[0].base_model_id, "usage-cached-model");
}

#[tokio::test]
async fn set_and_reset_pricing_catalog_source_persist_and_bump_settings_revision() {
    use asset_core::contracts::StateDomain;
    use asset_core::db::load_state_revisions_sqlx;

    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-source-rev-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();

    let initial = service
        .get_model_pricing_catalog_source()
        .await
        .expect("get initial source");
    assert_eq!(initial.origin, "default");
    assert_eq!(initial.source, initial.default_source);

    let rev_before = load_state_revisions_sqlx(pool)
        .await
        .expect("revisions before")
        .revision(StateDomain::Settings);

    let saved = service
        .set_model_pricing_catalog_source("https://models.dev/api.json".to_string())
        .await
        .expect("save custom source");
    assert_eq!(saved.origin, "database");
    assert_eq!(saved.source, "https://models.dev/api.json");

    let rev_after_set = load_state_revisions_sqlx(pool)
        .await
        .expect("revisions after set")
        .revision(StateDomain::Settings);
    assert!(
        rev_after_set > rev_before,
        "set_model_pricing_catalog_source must bump StateDomain::Settings"
    );

    let reset = service
        .reset_model_pricing_catalog_source()
        .await
        .expect("reset custom source");
    assert_eq!(reset.origin, "default");
    assert_eq!(reset.source, reset.default_source);

    let rev_after_reset = load_state_revisions_sqlx(pool)
        .await
        .expect("revisions after reset")
        .revision(StateDomain::Settings);
    assert!(
        rev_after_reset > rev_after_set,
        "reset_model_pricing_catalog_source must bump StateDomain::Settings"
    );
}

#[tokio::test]
async fn end_to_end_sync_fetches_configured_loopback_source_and_isolates_cache() {
    use crate::pricing::pricing_fetcher::LITELLM_PRIMARY_URL;
    use crate::pricing::pricing_source::PricingCatalogSource;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let payload = r#"{
        "custom-sync-model": {
            "input_cost_per_token": 0.000004,
            "output_cost_per_token": 0.000012,
            "litellm_provider": "openai"
        }
    }"#;
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-e2e-{}",
        uuid::Uuid::new_v4()
    ));
    let db_path = dir.join("app.sqlite");
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open app service");
    let pool = service.db.pool();

    let url = format!("http://{addr}/prices.json");
    let saved = service
        .set_model_pricing_catalog_source(url.clone())
        .await
        .expect("set loopback source");
    assert_eq!(saved.origin, "database");

    seed_usage_turn(
        pool,
        "default",
        "e2e-session",
        "e2e-turn-1",
        "custom-sync-model",
        "openai",
    )
    .await;

    let handle = service
        .start_model_pricing_sync(true, None)
        .expect("start real sync");
    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("sync finishes");
    assert_eq!(snapshot.state, TaskState::Succeeded);

    let row = get_local_model_pricing_sqlx(pool, "custom-sync-model")
        .await
        .expect("query local pricing")
        .expect("custom-sync-model should be priced from loopback source");
    assert_eq!(row.api_source_channel.as_deref(), Some("custom"));
    assert!((row.api_raw_input_per_million.unwrap_or_default() - 4.0).abs() < 1e-6);

    let custom_source = PricingCatalogSource::resolve(None, None, Some(&url));
    let custom_cache = PricingCache::for_db_path_and_source(&db_path, &custom_source);
    let default_cache = PricingCache::for_db_path(&db_path);
    assert!(
        custom_cache.path().exists(),
        "custom source cache must exist"
    );
    assert!(
        !default_cache.path().exists(),
        "default cache must remain untouched ({LITELLM_PRIMARY_URL})"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn pricing_sync_repairs_polluted_gateway_provider_and_bumps_revisions() {
    use asset_core::contracts::StateDomain;
    use asset_core::db::load_state_revisions_sqlx;

    let dir = std::env::temp_dir().join(format!(
        "assetiweave-pricing-sync-repair-{}",
        uuid::Uuid::new_v4()
    ));
    let service = AppService::open_with_db_path(dir.join("app.sqlite"))
        .await
        .expect("open app service");
    let pool = service.db.pool();

    upsert_local_api_price_sqlx(
        pool,
        "claude-sonnet-4-6",
        &LocalApiPrice {
            provider: "coralbricks".to_string(),
            source_channel: Some("litellm".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(99.0),
            output_per_million: Some(199.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed polluted gateway row");

    let rev_before = load_state_revisions_sqlx(pool)
        .await
        .expect("revisions before");

    let handle = service
        .start_model_pricing_sync_with_fetcher(false, |_rate: f64| {
            (
                7.25,
                TieredFetchOutcome {
                    channel: PricingSourceChannel::LiteLlm,
                    entries: vec![
                        RemoteReferenceEntry {
                            base_model_id: "claude-sonnet-4-6".to_string(),
                            provider: "coralbricks".to_string(),
                            raw_currency: "USD".to_string(),
                            raw_input_per_million: 99.0,
                            raw_output_per_million: 199.0,
                            ..Default::default()
                        },
                        RemoteReferenceEntry {
                            base_model_id: "claude-sonnet-4-6".to_string(),
                            provider: "anthropic".to_string(),
                            raw_currency: "USD".to_string(),
                            raw_input_per_million: 3.0,
                            raw_output_per_million: 15.0,
                            ..Default::default()
                        },
                    ],
                    rate: 7.25,
                    catalog_version: "litellm-repair".to_string(),
                    downgraded: false,
                    warning: None,
                },
            )
        })
        .expect("start repair sync");
    handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("repair sync finishes");

    let repaired = get_local_model_pricing_sqlx(pool, "claude-sonnet-4-6")
        .await
        .expect("load repaired")
        .expect("row exists");
    assert_eq!(repaired.provider, "anthropic");
    assert_eq!(repaired.api_raw_input_per_million, Some(3.0));
    assert_eq!(repaired.api_raw_output_per_million, Some(15.0));

    let rev_after = load_state_revisions_sqlx(pool)
        .await
        .expect("revisions after");
    assert!(
        rev_after.revision(StateDomain::Conversations)
            > rev_before.revision(StateDomain::Conversations),
        "pricing sync must bump StateDomain::Conversations"
    );
    assert!(
        rev_after.revision(StateDomain::Settings) > rev_before.revision(StateDomain::Settings),
        "pricing sync must bump StateDomain::Settings"
    );
}
