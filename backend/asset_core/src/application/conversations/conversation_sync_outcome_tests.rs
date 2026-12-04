use super::*;
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
};
use crate::backend::infrastructure::tasks::{
    ExternalRegistrationOutcome, TaskKind, TaskRuntime, TaskSpec,
};
use plugin_manager::EnabledPlugins;
use std::collections::BTreeMap;

fn adapter(id: &str, trust_state: ConversationAdapterTrustState) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state,
        protocol_version: Some(1),
        capabilities: vec!["list_sessions".to_string(), "read_session".to_string()],
        input_kinds: Vec::new(),
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn available(id: &str) -> ConversationAdapter {
    adapter(id, ConversationAdapterTrustState::Trusted)
}

fn unavailable(id: &str) -> ConversationAdapter {
    // An untrusted package is reported unavailable without touching the disk.
    adapter(id, ConversationAdapterTrustState::Untrusted)
}

fn enablement(bridge: &[(&str, &str)], declared: &[&str]) -> PluginEnablement {
    let mut plugins = EnabledPlugins::new();
    for id in declared {
        plugins.enable(id).expect("enable fixture id");
    }
    let bridge = bridge
        .iter()
        .map(|(adapter, package)| (adapter.to_string(), package.to_string()))
        .collect::<BTreeMap<_, _>>();
    PluginEnablement::new(plugins, bridge)
}

fn skip(adapter_id: &str, reason: &str) -> Value {
    serde_json::json!({ "source_id": format!("{adapter_id}-src"), "adapter_id": adapter_id, "reason": reason })
}

#[test]
fn empty_installation_is_no_installed_plugins() {
    let enablement = enablement(&[], &[]);
    let diagnostics = diagnose_sync(std::iter::empty(), &enablement, &[]);

    assert_eq!(diagnostics.outcome, SyncOutcome::NoInstalledPlugins);
    assert!(diagnostics.skipped_plugins.is_empty());
    assert!(diagnostics.outcome.is_empty_run());
    assert_eq!(diagnostics.outcome.as_str(), "no_installed_plugins");
}

#[test]
fn installed_but_undeclared_is_no_enabled_plugins() {
    let adapters = [available("claude-code")];
    let enablement = enablement(
        &[("claude-code", "com.assetiweave.claude-code-session")],
        &[],
    );
    let diagnostics = diagnose_sync(
        adapters.iter(),
        &enablement,
        &[skip("claude-code", "plugin_disabled")],
    );

    assert_eq!(diagnostics.outcome, SyncOutcome::NoEnabledPlugins);
    assert_eq!(
        diagnostics.skipped_plugins,
        vec![PluginSkipEntry {
            plugin_id: "com.assetiweave.claude-code-session".to_string(),
            reason: "plugin_disabled".to_string(),
        }]
    );
    assert_eq!(diagnostics.outcome.as_str(), "no_enabled_plugins");
}

#[test]
fn every_enabled_adapter_broken_is_enabled_plugins_unavailable() {
    let adapters = [unavailable("codex")];
    let enablement = enablement(&[("codex", "com.assetiweave.codex-session")], &["codex"]);
    let diagnostics = diagnose_sync(
        adapters.iter(),
        &enablement,
        &[skip("codex", "plugin_unavailable")],
    );

    assert_eq!(diagnostics.outcome, SyncOutcome::EnabledPluginsUnavailable);
    assert_eq!(
        diagnostics.skipped_plugins,
        vec![PluginSkipEntry {
            plugin_id: "com.assetiweave.codex-session".to_string(),
            reason: "plugin_unavailable".to_string(),
        }]
    );
    assert_eq!(diagnostics.outcome.as_str(), "enabled_plugins_unavailable");
}

#[test]
fn one_available_adapter_means_ran_and_lists_only_the_broken_one() {
    let adapters = [available("claude-code"), unavailable("codex")];
    let enablement = enablement(
        &[
            ("claude-code", "com.assetiweave.claude-code-session"),
            ("codex", "com.assetiweave.codex-session"),
        ],
        &["claude-code", "codex"],
    );
    let diagnostics = diagnose_sync(
        adapters.iter(),
        &enablement,
        &[skip("codex", "plugin_unavailable")],
    );

    assert_eq!(diagnostics.outcome, SyncOutcome::Ran);
    assert!(!diagnostics.outcome.is_empty_run());
    assert_eq!(
        diagnostics.skipped_plugins,
        vec![PluginSkipEntry {
            plugin_id: "com.assetiweave.codex-session".to_string(),
            reason: "plugin_unavailable".to_string(),
        }]
    );
}

#[test]
fn plugin_skips_are_deduplicated_by_package_id() {
    let adapters = [available("codex")];
    let enablement = enablement(&[("codex", "com.assetiweave.codex-session")], &[]);
    let diagnostics = diagnose_sync(
        adapters.iter(),
        &enablement,
        &[
            skip("codex", "plugin_disabled"),
            skip("codex", "plugin_disabled"),
        ],
    );

    assert_eq!(diagnostics.skipped_plugins.len(), 1);
    assert_eq!(
        diagnostics.skipped_plugins_value().as_array().map(Vec::len),
        Some(1)
    );
}

#[test]
fn empty_run_task_summary_states_the_reason_not_a_success_count() {
    let runtime = TaskRuntime::new();
    let spec = TaskSpec::new(TaskKind::ConversationSync, None).with_tenant_id("tenant-a");
    let task_id = match runtime.register_external(spec).expect("register task") {
        ExternalRegistrationOutcome::Started(s)
        | ExternalRegistrationOutcome::Existing(s)
        | ExternalRegistrationOutcome::Conflict(s) => s.task_id,
    };
    let diagnostics = SyncDiagnostics {
        outcome: SyncOutcome::NoEnabledPlugins,
        skipped_plugins: Vec::new(),
    };

    apply_sync_task_outcome(&runtime, &task_id, &diagnostics, 0, 0, 0);

    let snapshot = runtime.get(&task_id).expect("task snapshot");
    assert_eq!(snapshot.outcome, Some(TaskOutcome::Success));
    let summary = snapshot.result_summary.expect("empty run sets a summary");
    assert!(
        !summary.contains("成功同步"),
        "empty run must not claim a successful sync: {summary}"
    );
    assert!(
        summary.contains("未执行"),
        "empty run must state the reason: {summary}"
    );
    assert!(
        snapshot.error_summary.is_none(),
        "an empty run is not an error: {:?}",
        snapshot.error_summary
    );
}

#[test]
fn empty_run_summaries_state_the_reason_and_ran_has_none() {
    assert!(SyncOutcome::Ran.empty_run_summary().is_none());
    for outcome in [
        SyncOutcome::NoInstalledPlugins,
        SyncOutcome::NoEnabledPlugins,
        SyncOutcome::EnabledPluginsUnavailable,
    ] {
        let summary = outcome.empty_run_summary().expect("empty run has a reason");
        assert!(
            summary.contains("未执行"),
            "summary must state the run did nothing: {summary}"
        );
        assert!(
            !summary.contains("成功同步"),
            "empty run must not claim a successful sync: {summary}"
        );
    }
}
