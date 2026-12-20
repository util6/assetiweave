use super::*;
use crate::backend::store::conversations::local_model_binding_repo::{
    load_local_model_bindings_sqlx, normalize_raw_model_norm, upsert_local_model_binding_sqlx,
    LocalBindingAction, LocalModelBinding,
};
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, load_local_model_pricing_sqlx, upsert_local_override_price_sqlx,
    upsert_local_ref_price_sqlx, LocalOverridePrice, LocalReferencePrice,
};
use crate::backend::store::conversations::pricing_repo::get_pricing_metadata_sqlx;
use crate::backend::store::test_support::create_test_pool;
use sqlx::SqlitePool;

async fn seed_turn(pool: &SqlitePool, _tenant: &str, index: usize, model: &str, provider: &str) {
    let (head, tail) = crate::backend::domain::conversations::id::split_session_id_for_storage(
        "calibration-session",
        "cal-src",
        "calibration-session",
    );
    let canonical = crate::backend::domain::conversations::id::format_canonical_session_id(
        crate::backend::domain::ConversationRecordKind::Session,
        &head,
        &tail,
    );
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM conversation_sessions WHERE session_id = ?1 LIMIT 1")
            .bind(head.as_slice())
            .fetch_optional(pool)
            .await
            .expect("check calibration session");
    if exists.is_none() {
        crate::backend::store::test_support::seed_three_tier_session_sqlx(
            pool,
            &crate::backend::store::test_support::SeedSessionRow {
                kind: crate::backend::domain::ConversationRecordKind::Session,
                id_hint: "calibration-session",
                source_id: "cal-src",
                adapter_id: "cal-ad",
                external_id: "calibration-session",
                title: "calibration-session",
                created_at: "2026-11-20T00:00:00Z",
                imported_at: "2026-11-20T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("seed calibration session");
    }
    crate::backend::store::test_support::seed_three_tier_turn_sqlx(
        pool,
        &crate::backend::store::test_support::SeedTurnRow {
            kind: crate::backend::domain::ConversationRecordKind::Session,
            session_id: head,
            canonical_session_id: &canonical,
            turn_index: index as i64,
            prompt: "q",
            started_at: "2026-11-20T00:00:00Z",
            imported_at: "2026-11-20T00:00:00Z",
            model: Some(model),
            usage: crate::backend::domain::TurnUsage::decode_json(&format!(
                r#"{{"in":1000,"p":"{provider}"}}"#
            )),
            ..Default::default()
        },
    )
    .await
    .expect("seed turn usage");
}

fn binding_for<'a>(bindings: &'a [LocalModelBinding], raw: &str) -> &'a LocalModelBinding {
    let norm = normalize_raw_model_norm(raw);
    bindings
        .iter()
        .find(|binding| binding.raw_model_norm == norm)
        .unwrap_or_else(|| panic!("expected ledger row for {raw:?}"))
}

/// Old reference snapshot lives on a dirty/alias key; the canonical row is empty.
/// Calibration must move the snapshot over, delete the old key, and do nothing on a
/// second pass.
#[tokio::test(flavor = "multi_thread")]
async fn merges_dirty_pricing_row_into_canonical_base_without_losing_reference() {
    let pool = create_test_pool().await;
    let _tenant = "cal-merge";

    upsert_local_ref_price_sqlx(
        &pool,
        "Gemini 4 Neon (High)",
        &LocalReferencePrice {
            provider: "relay-vendor".to_string(),
            source_channel: Some("bundled".to_string()),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(1.25),
            cache_read_per_million: Some(0.1),
            output_per_million: Some(5.0),
            synced_at: Some("2026-11-20T00:00:00Z".to_string()),
            ..Default::default()
        },
    )
    .await
    .expect("seed dirty reference row");
    upsert_local_ref_price_sqlx(&pool, "gemini-4-neon", &LocalReferencePrice::default())
        .await
        .expect("seed canonical placeholder row");

    let report = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate");
    assert_eq!(
        report,
        LedgerCalibrationReport {
            auto_inserted: 0,
            auto_recomputed: 0,
            pricing_rows_merged: 1,
        }
    );

    let rows = load_local_model_pricing_sqlx(&pool)
        .await
        .expect("load pricing rows");
    assert_eq!(rows.len(), 1, "old dirty key must be deleted");
    let row = &rows[0];
    assert_eq!(row.base_model_id, "gemini-4-neon");
    assert_eq!(row.provider, "relay-vendor");
    assert_eq!(row.ref_source_channel.as_deref(), Some("bundled"));
    assert_eq!(row.ref_raw_currency.as_deref(), Some("USD"));
    assert_eq!(row.ref_raw_input_per_million, Some(1.25));
    assert_eq!(row.ref_raw_cache_read_per_million, Some(0.1));
    assert_eq!(row.ref_raw_output_per_million, Some(5.0));
    assert_eq!(row.ref_synced_at.as_deref(), Some("2026-11-20T00:00:00Z"));
    assert!(!row.price_locked);

    let second = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("second calibrate");
    assert_eq!(second, LedgerCalibrationReport::default());
    assert_eq!(
        load_local_model_pricing_sqlx(&pool)
            .await
            .expect("reload pricing rows"),
        rows
    );
}

/// A manual lock on the old key is inherited only while the canonical row is
/// unlocked. An existing canonical lock always wins.
#[tokio::test(flavor = "multi_thread")]
async fn inherits_lock_from_old_row_unless_canonical_is_already_locked() {
    let pool = create_test_pool().await;

    // Case 1: canonical unlocked, old key locked with no currency -> CNY default.
    let _unlocked_tenant = "cal-lock-inherit";
    upsert_local_override_price_sqlx(
        &pool,
        "Gemini 4 Neon (High)",
        &LocalOverridePrice {
            currency: String::new(),
            input_per_million: 3.5,
            cache_read_per_million: 0.2,
            cache_write_per_million: 0.3,
            reasoning_per_million: 0.0,
            output_per_million: 7.0,
        },
    )
    .await
    .expect("seed old locked row");
    upsert_local_ref_price_sqlx(
        &pool,
        "gemini-4-neon",
        &LocalReferencePrice {
            provider: "gemini".to_string(),
            input_per_million: Some(1.0),
            output_per_million: Some(2.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed canonical unlocked row");

    calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate inherited lock");

    let canonical = get_local_model_pricing_sqlx(&pool, "gemini-4-neon")
        .await
        .expect("load canonical")
        .expect("canonical row");
    assert!(canonical.price_locked);
    assert_eq!(canonical.override_currency.as_deref(), Some("CNY"));
    assert_eq!(canonical.override_input_per_million, Some(3.5));
    assert_eq!(canonical.override_cache_read_per_million, Some(0.2));
    assert_eq!(canonical.override_cache_write_per_million, Some(0.3));
    assert_eq!(canonical.override_output_per_million, Some(7.0));
    assert!(
        get_local_model_pricing_sqlx(&pool, "Gemini 4 Neon (High)")
            .await
            .expect("load old row")
            .is_none(),
        "old row must be deleted"
    );

    // Case 2: canonical already locked -> its override survives, old override dropped.
    let _locked_tenant = "cal-lock-keep";
    upsert_local_override_price_sqlx(
        &pool,
        "Gemini 4 Neon (High)",
        &LocalOverridePrice {
            currency: "USD".to_string(),
            input_per_million: 1.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 1.0,
        },
    )
    .await
    .expect("seed old locked row");
    upsert_local_override_price_sqlx(
        &pool,
        "gemini-4-neon",
        &LocalOverridePrice {
            currency: "CNY".to_string(),
            input_per_million: 9.0,
            cache_read_per_million: 0.9,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 99.0,
        },
    )
    .await
    .expect("seed canonical locked row");

    calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate kept lock");

    let canonical = get_local_model_pricing_sqlx(&pool, "gemini-4-neon")
        .await
        .expect("load canonical")
        .expect("canonical row");
    assert!(canonical.price_locked);
    assert_eq!(canonical.override_currency.as_deref(), Some("CNY"));
    assert_eq!(canonical.override_input_per_million, Some(9.0));
    assert_eq!(canonical.override_cache_read_per_million, Some(0.9));
    assert_eq!(canonical.override_output_per_million, Some(99.0));
}

/// Explicit rebind / ignore decisions are never overwritten, and auto backfill must
/// not insert a competing row for the same normalized raw name.
#[tokio::test(flavor = "multi_thread")]
async fn keeps_rebind_and_ignore_rows_untouched() {
    let pool = create_test_pool().await;
    let tenant = "cal-explicit";

    seed_turn(&pool, tenant, 0, "custom-rebind-raw", "vendor").await;
    seed_turn(&pool, tenant, 1, "noise-model", "relay").await;

    upsert_local_model_binding_sqlx(
        &pool,
        "custom-rebind-raw",
        "vendor",
        LocalBindingAction::Rebind,
        Some("gpt-4o"),
    )
    .await
    .expect("seed rebind");
    upsert_local_model_binding_sqlx(
        &pool,
        "noise-model",
        "relay",
        LocalBindingAction::Ignore,
        None,
    )
    .await
    .expect("seed ignore");

    let before = load_local_model_bindings_sqlx(&pool)
        .await
        .expect("load ledger before");

    let report = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate");
    assert_eq!(
        report.auto_inserted, 0,
        "explicit rows must not get auto siblings"
    );
    assert_eq!(report.auto_recomputed, 0);

    let after = load_local_model_bindings_sqlx(&pool)
        .await
        .expect("load ledger after");
    assert_eq!(after, before, "rebind / ignore rows must be byte-identical");

    let rebind = binding_for(&after, "custom-rebind-raw");
    assert_eq!(rebind.action, LocalBindingAction::Rebind);
    assert_eq!(rebind.target_base_model_id.as_deref(), Some("gpt-4o"));
    let ignore = binding_for(&after, "noise-model");
    assert_eq!(ignore.action, LocalBindingAction::Ignore);
    assert_eq!(ignore.target_base_model_id, None);
    assert_eq!(after.len(), 2, "no auto row may shadow explicit decisions");
}

/// Observed usage models without a ledger entry become `auto` rows; dirty names are
/// recorded with a NULL target so "seen but unmergeable" is never lost.
#[tokio::test(flavor = "multi_thread")]
async fn backfills_auto_rows_for_observed_usage_models() {
    let pool = create_test_pool().await;
    let tenant = "cal-auto";

    seed_turn(&pool, tenant, 0, "GPT-4o", "openai").await;
    seed_turn(&pool, tenant, 1, "gpt-4o-2024-08-06", "openai").await;
    seed_turn(&pool, tenant, 2, "\"broken\"\nmodel", "relay").await;

    let report = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate");
    assert_eq!(report.auto_inserted, 3);

    let bindings = load_local_model_bindings_sqlx(&pool)
        .await
        .expect("load ledger");
    let plain = binding_for(&bindings, "GPT-4o");
    assert_eq!(plain.action, LocalBindingAction::Auto);
    assert_eq!(plain.target_base_model_id.as_deref(), Some("gpt-4o"));
    let dated = binding_for(&bindings, "gpt-4o-2024-08-06");
    assert_eq!(dated.target_base_model_id.as_deref(), Some("gpt-4o"));
    let dirty = binding_for(&bindings, "\"broken\"\nmodel");
    assert_eq!(dirty.action, LocalBindingAction::Auto);
    assert_eq!(
        dirty.target_base_model_id, None,
        "dirty text must be recorded as unmergeable"
    );

    let second = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("second calibrate");
    assert_eq!(second, LedgerCalibrationReport::default());
}

/// A freshly migrated database runs the calibration exactly once; the metadata
/// marker short-circuits every later call.
#[tokio::test(flavor = "multi_thread")]
async fn ensure_runs_once_after_migration() {
    let pool = create_test_pool().await;
    let _tenant = "cal-ensure";

    assert!(ensure_pricing_ledger_calibrated_sqlx(&pool)
        .await
        .expect("first ensure"));
    assert!(!ensure_pricing_ledger_calibrated_sqlx(&pool)
        .await
        .expect("second ensure"));
    assert_eq!(
        get_pricing_metadata_sqlx(&pool, LEDGER_CALIBRATED_METADATA_KEY)
            .await
            .expect("read marker")
            .as_deref(),
        Some("1")
    );
}

/// Two rows differing only by letter case are distinct primary keys for SQLite but a
/// single key for the in-memory resolver. Merging them must keep both the lock and the
/// reference price, and must be idempotent.
#[tokio::test(flavor = "multi_thread")]
async fn merges_case_only_duplicate_rows_without_losing_lock_or_reference() {
    let pool = create_test_pool().await;
    let _tenant = "cal-case-dup";

    upsert_local_override_price_sqlx(
        &pool,
        "gemini-4-neon",
        &LocalOverridePrice {
            currency: "CNY".to_string(),
            input_per_million: 10.0,
            cache_read_per_million: 0.0,
            cache_write_per_million: 0.0,
            reasoning_per_million: 0.0,
            output_per_million: 20.0,
        },
    )
    .await
    .expect("seed locked canonical row");
    upsert_local_ref_price_sqlx(
        &pool,
        "Gemini-4-Neon",
        &LocalReferencePrice {
            provider: "google".to_string(),
            raw_currency: Some("USD".to_string()),
            input_per_million: Some(1.0),
            output_per_million: Some(2.0),
            ..Default::default()
        },
    )
    .await
    .expect("seed case-variant reference row");

    let report = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate");
    assert_eq!(
        report.pricing_rows_merged, 1,
        "the case variant must be folded"
    );

    let rows = load_local_model_pricing_sqlx(&pool)
        .await
        .expect("load pricing rows");
    assert_eq!(rows.len(), 1, "only the canonical spelling may survive");
    let row = &rows[0];
    assert_eq!(row.base_model_id, "gemini-4-neon");
    assert!(row.price_locked, "the lock must not be lost");
    assert_eq!(row.override_input_per_million, Some(10.0));
    assert_eq!(row.override_output_per_million, Some(20.0));
    assert_eq!(
        row.ref_raw_input_per_million,
        Some(1.0),
        "the reference snapshot must be inherited from the variant"
    );
    assert_eq!(row.ref_raw_output_per_million, Some(2.0));

    let again = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("recalibrate");
    assert_eq!(
        again,
        LedgerCalibrationReport::default(),
        "a second pass must be a no-op"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn merges_tag_ids_across_duplicate_rows_into_canonical_base() {
    use crate::backend::store::conversations::local_pricing_repo::upsert_local_model_tag_ids_sqlx;

    let pool = create_test_pool().await;
    let _tenant = "cal-tags-merge";

    upsert_local_model_tag_ids_sqlx(&pool, "gemini-4-neon", &["tag_plan".to_string()])
        .await
        .expect("seed canon tag");
    upsert_local_model_tag_ids_sqlx(
        &pool,
        "Gemini 4 Neon (High)",
        &["tag_plan".to_string(), "tag_main".to_string()],
    )
    .await
    .expect("seed display tag");
    upsert_local_model_tag_ids_sqlx(&pool, "Gemini-4-Neon", &["tag_extra".to_string()])
        .await
        .expect("seed case tag");

    let report = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("calibrate");
    assert_eq!(report.pricing_rows_merged, 2);

    let rows = load_local_model_pricing_sqlx(&pool)
        .await
        .expect("load rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].base_model_id, "gemini-4-neon");
    assert_eq!(rows[0].tag_ids, vec!["tag_plan", "tag_main", "tag_extra"]);

    let second = calibrate_pricing_ledger_sqlx(&pool)
        .await
        .expect("second calibrate");
    assert_eq!(second, LedgerCalibrationReport::default());
}
