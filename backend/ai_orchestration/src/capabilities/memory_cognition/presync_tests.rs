use std::time::Duration;

use asset_core::contracts::AppError;
use serde_json::json;

use super::*;
use crate::test_support::{test_ctx, FakePort};

#[test]
fn presync_budget_parses_env_or_falls_back_to_ten_seconds() {
    assert_eq!(presync_budget_from(None), Duration::from_millis(10_000));
    assert_eq!(
        presync_budget_from(Some("bad")),
        Duration::from_millis(10_000)
    );
    assert_eq!(
        presync_budget_from(Some("2500")),
        Duration::from_millis(2_500)
    );
}

#[test]
fn classify_presync_folds_all_five_states_without_panicking() {
    assert_eq!(
        classify_presync_result(&json!({ "outcome": "no_installed_plugins" }), 10_000).status,
        "empty"
    );
    assert_eq!(
        classify_presync_result(
            &json!({
                "outcome": "ran",
                "results": [{ "source_id": "s1" }],
                "errors": [],
                "skippedPlugins": [{ "pluginId": "p1", "reason": "plugin_disabled" }]
            }),
            10_000
        ),
        MemoryPresyncOutcome {
            status: "ok".to_string(),
            warning: None,
        }
    );

    let partial = classify_presync_result(
        &json!({
            "outcome": "ran",
            "results": [{ "source_id": "s1" }],
            "errors": [{ "adapter_id": "codex", "message": "exit 1" }]
        }),
        10_000,
    );
    assert_eq!(partial.status, "partial");
    assert!(partial.warning.unwrap().contains("codex (exit 1)"));

    let failed = classify_presync_result(
        &json!({
            "outcome": "ran",
            "results": [],
            "errors": [{ "adapter_id": "claude", "message": "boom" }]
        }),
        10_000,
    );
    assert_eq!(failed.status, "failed");
    assert!(failed.warning.unwrap().contains("claude (boom)"));

    let timed_out_partial = classify_presync_result(
        &json!({
            "outcome": "ran",
            "results": [{ "source_id": "s1" }],
            "errors": [{ "adapter_id": "codex", "message": "budget cancelled" }]
        }),
        10_000,
    );
    assert_eq!(timed_out_partial.status, "failed");
    assert!(timed_out_partial
        .warning
        .unwrap()
        .contains("timed out after 10000ms"));

    let unavailable_only = classify_presync_result(
        &json!({
            "outcome": "ran",
            "results": [],
            "errors": [],
            "skippedPlugins": [{ "pluginId": "p2", "reason": "binary_missing" }]
        }),
        10_000,
    );
    assert_eq!(unavailable_only.status, "partial");
    assert!(unavailable_only
        .warning
        .unwrap()
        .contains("p2 (binary_missing)"));

    let err = classify_presync_error(&AppError::Timeout("deadline".to_string()), 5_000);
    assert_eq!(err.status, "failed");
    assert!(err.warning.unwrap().contains("5000ms"));
}

#[tokio::test]
async fn run_memory_presync_skips_when_no_sync_and_folds_zero_budget_timeout() {
    let (_dir, ctx) = test_ctx(FakePort::new(vec![], vec![]), json!({})).await;

    let skipped = run_memory_presync(&ctx, true).await;
    assert_eq!(skipped.status, "skipped");
    assert!(skipped.warning.is_none());

    // Zero budget deterministically triggers cancellation/timeout without panicking or returning Err.
    let zero_budget = run_memory_presync_with_budget(&ctx, Duration::from_millis(0)).await;
    assert!(
        matches!(zero_budget.status.as_str(), "failed" | "empty"),
        "unexpected zero-budget outcome: {zero_budget:?}"
    );
}
