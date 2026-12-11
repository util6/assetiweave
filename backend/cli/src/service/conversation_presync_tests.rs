use super::*;
use asset_core::application::AppError;
use serde_json::json;

fn assert_single_line(warning: &str) {
    assert!(
        !warning.contains('\n'),
        "warning must be a single line: {warning}"
    );
    assert!(
        !warning.contains('\r'),
        "warning must not contain CR: {warning}"
    );
    assert!(
        !warning.contains("Hint:"),
        "warning must not carry guidance: {warning}"
    );
}

#[test]
fn clean_run_is_ok_without_warning() {
    let value = json!({
        "outcome": "ran",
        "results": [{ "source_id": "codex-live" }],
        "errors": [],
        "skippedPlugins": []
    });
    let outcome = classify_sync_result(&value, DEFAULT_SYNC_TIMEOUT_MS);
    assert_eq!(outcome.status, ConversationSyncStatus::Ok);
    assert_eq!(outcome.warning, None);
}

#[test]
fn every_non_ran_outcome_folds_into_empty() {
    for outcome in [
        "no_installed_plugins",
        "no_enabled_plugins",
        "enabled_plugins_unavailable",
    ] {
        let value =
            json!({ "outcome": outcome, "results": [], "errors": [], "skippedPlugins": [] });
        let classified = classify_sync_result(&value, DEFAULT_SYNC_TIMEOUT_MS);
        assert_eq!(
            classified.status,
            ConversationSyncStatus::Empty,
            "{outcome} must map to empty"
        );
        assert_eq!(classified.warning, None, "{outcome} must not warn");
    }
}

#[test]
fn no_successful_source_folds_into_failed_and_names_the_adapter() {
    let value = json!({
        "outcome": "ran",
        "results": [],
        "errors": [{ "source_id": "codex-live", "adapter_id": "codex", "message": "adapter exited 1" }],
        "skippedPlugins": []
    });
    let outcome = classify_sync_result(&value, DEFAULT_SYNC_TIMEOUT_MS);
    assert_eq!(outcome.status, ConversationSyncStatus::Failed);
    let warning = outcome.warning.expect("failed must carry a warning");
    assert_single_line(&warning);
    assert!(
        warning.contains("codex"),
        "must name the adapter: {warning}"
    );
    assert!(
        warning.contains("adapter exited 1"),
        "must name the cause: {warning}"
    );
}

#[test]
fn some_sources_failing_folds_into_partial() {
    let value = json!({
        "outcome": "ran",
        "results": [{ "source_id": "claude-code-live" }],
        "errors": [{ "source_id": "codex-live", "adapter_id": "codex", "message": "adapter exited 1" }],
        "skippedPlugins": []
    });
    let outcome = classify_sync_result(&value, DEFAULT_SYNC_TIMEOUT_MS);
    assert_eq!(outcome.status, ConversationSyncStatus::Partial);
    let warning = outcome.warning.expect("partial must carry a warning");
    assert_single_line(&warning);
    assert!(
        warning.contains("codex"),
        "must name the failed adapter: {warning}"
    );
}

#[test]
fn cancellation_wins_over_partial_even_when_some_sources_succeeded() {
    // spec: 「failed：同步整体报错（如 SQLite 锁竞争、运行时错误）**或超时取消**」。
    // 只要有一个取消/超时项，本轮就是被掐断的，不能因为另一个数据源成功就报 partial。
    let value = json!({
        "outcome": "ran",
        "results": [{ "source_id": "claude-code-live" }],
        "errors": [{ "source_id": "codex-live", "adapter_id": "codex", "message": "conversation sync cancelled" }],
        "skippedPlugins": []
    });
    let outcome = classify_sync_result(&value, 1);
    assert_eq!(outcome.status, ConversationSyncStatus::Failed);
    let warning = outcome.warning.expect("timeout must warn");
    assert_single_line(&warning);
    assert!(warning.contains("timed out"), "{warning}");
    assert!(warning.contains("1ms"), "{warning}");
}

#[test]
fn typed_timeout_and_cancelled_errors_are_classified_as_timeouts() {
    for error in [
        AppError::Timeout("budget exhausted".to_string()),
        AppError::Cancelled("conversation sync cancelled".to_string()),
    ] {
        let outcome = classify_sync_error(&error, 250);
        assert_eq!(outcome.status, ConversationSyncStatus::Failed);
        let warning = outcome.warning.expect("timeout must warn");
        assert_single_line(&warning);
        assert!(warning.contains("timed out"), "{warning}");
        assert!(warning.contains("250ms"), "{warning}");
        assert!(warning.contains("stale"), "{warning}");
    }
}

#[test]
fn non_timeout_errors_are_not_labelled_as_timeouts() {
    let outcome = classify_sync_error(
        &AppError::External("adapter exited 1".to_string()),
        DEFAULT_SYNC_TIMEOUT_MS,
    );
    let warning = outcome.warning.expect("failed must warn");
    assert_single_line(&warning);
    assert!(!warning.contains("timed out"), "{warning}");
    assert!(warning.contains("adapter exited 1"), "{warning}");
}

#[test]
fn disabled_plugins_do_not_downgrade_ok_to_partial() {
    let value = json!({
        "outcome": "ran",
        "results": [{ "source_id": "codex-live" }],
        "errors": [],
        "skippedPlugins": [{ "pluginId": "com.assetiweave.disabled", "reason": "plugin_disabled" }]
    });
    let outcome = classify_sync_result(&value, DEFAULT_SYNC_TIMEOUT_MS);
    assert_eq!(outcome.status, ConversationSyncStatus::Ok);
    assert_eq!(outcome.warning, None);
}

#[test]
fn unavailable_enabled_plugin_folds_into_partial_and_excludes_disabled() {
    let value = json!({
        "outcome": "ran",
        "results": [{ "source_id": "codex-live" }],
        "errors": [],
        "skippedPlugins": [
            { "pluginId": "com.assetiweave.disabled", "reason": "plugin_disabled" },
            { "pluginId": "com.assetiweave.broken", "reason": "plugin_unavailable" }
        ]
    });
    let outcome = classify_sync_result(&value, DEFAULT_SYNC_TIMEOUT_MS);
    assert_eq!(outcome.status, ConversationSyncStatus::Partial);
    let warning = outcome.warning.expect("partial must carry a warning");
    assert_single_line(&warning);
    assert!(warning.contains("com.assetiweave.broken"), "{warning}");
    assert!(warning.contains("plugin_unavailable"), "{warning}");
    assert!(
        !warning.contains("com.assetiweave.disabled"),
        "disabled plugin must not pollute partial warning: {warning}"
    );
}

#[test]
fn budget_cancellation_reported_as_a_source_error_folds_into_failed_timeout() {
    let value = json!({
        "outcome": "ran",
        "results": [],
        "errors": [{ "source_id": "codex-live", "adapter_id": "codex", "message": "conversation sync cancelled" }],
        "skippedPlugins": []
    });
    let outcome = classify_sync_result(&value, 1);
    assert_eq!(outcome.status, ConversationSyncStatus::Failed);
    let warning = outcome.warning.expect("timeout must warn");
    assert_single_line(&warning);
    assert!(warning.contains("timed out"), "{warning}");
    assert!(warning.contains("1ms"), "must name the budget: {warning}");
}

#[test]
fn sync_errors_fold_into_failed_with_a_single_line_warning() {
    let failed = classify_sync_error(
        &AppError::Storage("store exploded\nsecond line".to_string()),
        DEFAULT_SYNC_TIMEOUT_MS,
    );
    assert_eq!(failed.status, ConversationSyncStatus::Failed);
    let warning = failed.warning.expect("failed must warn");
    assert_single_line(&warning);
    assert!(warning.contains("store exploded"), "{warning}");
    assert!(warning.contains("second line"), "{warning}");
}

#[test]
fn budget_exhaustion_folds_into_failed_and_mentions_the_budget() {
    let timed_out = classify_sync_error(
        &AppError::Timeout(
            "conversation presync exceeded 1ms budget: cancelled (conversation sync cancelled)"
                .to_string(),
        ),
        1,
    );
    assert_eq!(timed_out.status, ConversationSyncStatus::Failed);
    let warning = timed_out.warning.expect("timeout must warn");
    assert_single_line(&warning);
    assert!(warning.contains("1ms"), "must name the budget: {warning}");
}

#[test]
fn budget_falls_back_to_ten_seconds_when_unset_or_unparsable() {
    assert_eq!(
        sync_budget_from(None),
        std::time::Duration::from_millis(10_000)
    );
    assert_eq!(
        sync_budget_from(Some("not-a-number")),
        std::time::Duration::from_millis(10_000)
    );
    assert_eq!(
        sync_budget_from(Some(" 250 ")),
        std::time::Duration::from_millis(250)
    );
}

#[test]
fn web_scope_adapter_is_detected_by_capability_or_suffix() {
    let adapters = vec![web_capability_adapter("chatgpt")];
    assert!(adapter_is_web_scope(&adapters, "chatgpt"));
    assert!(adapter_is_web_scope(&[], "chatgpt-web"));
    assert!(!adapter_is_web_scope(&[], "codex"));
    assert!(!adapter_is_web_scope(&[session_adapter("codex")], "codex"));
}

fn web_capability_adapter(id: &str) -> asset_core::domain::conversations::ConversationAdapter {
    let mut adapter = session_adapter(id);
    adapter.capabilities = vec!["probe".to_string(), "web_records".to_string()];
    adapter
}

fn session_adapter(id: &str) -> asset_core::domain::conversations::ConversationAdapter {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "name": "fixture",
        "kind": "external",
        "version": "1.0.0",
        "enabled": true,
        "manifest_path": "/tmp/manifest.json",
        "executable_path": "/tmp/adapter.sh",
        "content_hash": null,
        "trusted_hash": null,
        "trust_state": "trusted",
        "protocol_version": 1,
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["live"],
        "card_contract_version": null,
        "card_kinds": [],
        "projection_version": null,
        "app_kind": null,
        "created_at": "2026-01-01T00:00:00+00:00",
        "updated_at": "2026-01-01T00:00:00+00:00"
    }))
    .expect("conversation adapter fixture deserializes")
}

#[test]
fn status_strings_are_the_json_contract() {
    assert_eq!(ConversationSyncStatus::Ok.as_str(), "ok");
    assert_eq!(ConversationSyncStatus::Partial.as_str(), "partial");
    assert_eq!(ConversationSyncStatus::Failed.as_str(), "failed");
    assert_eq!(ConversationSyncStatus::Empty.as_str(), "empty");
    assert_eq!(ConversationSyncStatus::Skipped.as_str(), "skipped");
}
