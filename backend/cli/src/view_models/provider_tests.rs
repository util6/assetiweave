//! `provider list` / `provider inspect` 的双模式契约（#381）。

use super::test_support::{instance, managed_runtime, model, snapshot};
use super::*;
use crate::args::provider::ProviderKindFilter;
use agent_contracts::{DriverKind, ProviderHealthState};
use agent_providers::RuntimeForm;

fn rows_text(view: &ProviderListViewModel) -> String {
    let ctx = OutputContext::new(crate::args::OutputFormat::Table, false, false);
    let mut buffer: Vec<u8> = Vec::new();
    view.render_human(&mut buffer, &ctx).expect("human render");
    String::from_utf8(buffer).expect("utf8")
}

#[test]
fn list_joins_runtime_rows_with_default_instance_health() {
    let runtimes = vec![managed_runtime(
        DriverKind::Claude,
        RuntimeForm::BinaryArchive,
        "1.0.0",
    )];
    let instances = vec![
        instance("claude", DriverKind::Claude, true),
        instance("codex", DriverKind::Codex, true),
    ];
    let statuses = vec![
        snapshot(
            "claude",
            DriverKind::Claude,
            ProviderHealthState::Ready,
            true,
        ),
        snapshot("codex", DriverKind::Codex, ProviderHealthState::Error, true),
    ];

    let view = ProviderListViewModel::from_parts(&runtimes, &instances, &statuses, false, None);
    assert_eq!(view.rows.len(), 2);

    let claude = view
        .rows
        .iter()
        .find(|row| row.id == "claude")
        .expect("claude row");
    assert_eq!(claude.status, "ready");
    assert_eq!(claude.kind, "builtin");
    assert_eq!(claude.version.as_deref(), Some("1.0.0"));
    assert!(claude.runtime.as_ref().expect("runtime").form.as_deref() == Some("binary"));

    let codex = view
        .rows
        .iter()
        .find(|row| row.id == "codex")
        .expect("codex row");
    assert_eq!(codex.status, "error");
    assert!(
        codex.runtime.is_none(),
        "seeded-but-uninstalled row must stay visible"
    );
}

#[test]
fn list_filters_by_kind_and_enabled_state() {
    let runtimes = vec![
        managed_runtime(DriverKind::Claude, RuntimeForm::BinaryArchive, "1.0.0"),
        managed_runtime(
            DriverKind::Custom("mock-acp".to_string()),
            RuntimeForm::Npx,
            "2.0.0",
        ),
        managed_runtime(
            DriverKind::Custom("idle-acp".to_string()),
            RuntimeForm::Npx,
            "3.0.0",
        ),
    ];
    let instances = vec![
        instance("claude", DriverKind::Claude, true),
        instance("mock-acp", DriverKind::Custom("mock-acp".to_string()), true),
        instance(
            "idle-acp",
            DriverKind::Custom("idle-acp".to_string()),
            false,
        ),
    ];
    let statuses: Vec<_> = instances
        .iter()
        .map(|record| {
            snapshot(
                record.instance_id().as_str(),
                record.driver().clone(),
                ProviderHealthState::Ready,
                record.config.enabled,
            )
        })
        .collect();

    let acp = ProviderListViewModel::from_parts(
        &runtimes,
        &instances,
        &statuses,
        false,
        Some(ProviderKindFilter::Acp),
    );
    assert_eq!(acp.rows.len(), 2);
    assert!(acp.rows.iter().all(|row| row.kind == "acp"));

    let enabled = ProviderListViewModel::from_parts(&runtimes, &instances, &statuses, true, None);
    assert_eq!(enabled.rows.len(), 2);
    assert!(enabled
        .rows
        .iter()
        .all(|row| row.enabled && row.runtime.is_some()));
}

#[test]
fn list_prefers_the_enabled_instance_as_the_default_row() {
    let runtimes = vec![managed_runtime(
        DriverKind::Claude,
        RuntimeForm::Npx,
        "1.0.0",
    )];
    let instances = vec![
        instance("claude-alt", DriverKind::Claude, false),
        instance("claude", DriverKind::Claude, true),
    ];
    let view = ProviderListViewModel::from_parts(&runtimes, &instances, &[], false, None);
    assert_eq!(view.rows.len(), 1);
    assert_eq!(view.rows[0].id, "claude");
}

#[test]
fn list_human_output_is_compact_and_actionable() {
    let runtimes = vec![managed_runtime(
        DriverKind::Claude,
        RuntimeForm::BinaryArchive,
        "1.0.0",
    )];
    let instances = vec![instance("claude", DriverKind::Claude, true)];
    let statuses = vec![snapshot(
        "claude",
        DriverKind::Claude,
        ProviderHealthState::Ready,
        true,
    )];
    let view = ProviderListViewModel::from_parts(&runtimes, &instances, &statuses, false, None);
    let text = rows_text(&view);
    assert!(text.contains("STATUS"), "{text}");
    assert!(text.contains("Total: 1 provider rows"), "{text}");
    assert!(text.contains("aiwc provider inspect claude"), "{text}");
}

#[test]
fn list_json_contract_has_no_extra_keys() {
    let runtimes = vec![managed_runtime(
        DriverKind::Claude,
        RuntimeForm::BinaryArchive,
        "1.0.0",
    )];
    let instances = vec![instance("claude", DriverKind::Claude, true)];
    let statuses = vec![snapshot(
        "claude",
        DriverKind::Claude,
        ProviderHealthState::Ready,
        true,
    )];
    let view = ProviderListViewModel::from_parts(&runtimes, &instances, &statuses, false, None);
    let json = view.to_json_data();
    let row = &json["providers"][0];
    let mut keys: Vec<&str> = row
        .as_object()
        .expect("row object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "connectivity",
            "displayName",
            "driver",
            "enabled",
            "id",
            "kind",
            "runtime",
            "status",
            "version"
        ]
    );
    let mut runtime_keys: Vec<&str> = row["runtime"]
        .as_object()
        .expect("runtime object")
        .keys()
        .map(String::as_str)
        .collect();
    runtime_keys.sort_unstable();
    assert_eq!(runtime_keys, ["form", "path", "source", "version"]);
}

#[test]
fn inspect_projects_runtime_status_and_capabilities() {
    let record = instance("claude", DriverKind::Claude, true);
    let runtime = managed_runtime(DriverKind::Claude, RuntimeForm::BinaryArchive, "1.0.0");
    let status = snapshot(
        "claude",
        DriverKind::Claude,
        ProviderHealthState::Ready,
        true,
    );
    let view = ProviderDetailViewModel::from_parts(
        "claude".to_string(),
        Some(&record),
        Some(&runtime),
        Some(&status),
        vec![model("demo-model")],
    );

    assert_eq!(view.kind, "builtin");
    assert_eq!(view.auth_status, "authenticated");
    assert!(view
        .capabilities
        .contains(&"supports_streaming".to_string()));

    let json = view.to_json_data();
    let mut keys: Vec<&str> = json
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "accountIdentifier",
            "authStatus",
            "capabilities",
            "connectivity",
            "cooldownUntil",
            "displayName",
            "driver",
            "enabled",
            "id",
            "installed",
            "kind",
            "models",
            "modelsRetained",
            "runtime",
            "status",
            "version"
        ]
    );
    assert_eq!(json["models"][0]["slug"], "demo-model");
}

#[test]
fn inspect_without_runtime_reports_not_installed() {
    let record = instance("claude", DriverKind::Claude, true);
    let view = ProviderDetailViewModel::from_parts(
        "claude".to_string(),
        Some(&record),
        None,
        None,
        Vec::new(),
    );
    assert!(!view.installed);
    assert_eq!(view.status, "uninstalled");
    assert!(view.runtime.is_none());
}

#[test]
fn installed_runtime_without_cached_status_reports_installed_and_joins_generic_acp() {
    let mut record = instance("mock-acp", DriverKind::GenericAcp, true);
    record.config.driver_config = Some(serde_json::json!({ "agent": "mock-acp" }));
    let runtime = managed_runtime(
        DriverKind::Custom("mock-acp".to_string()),
        RuntimeForm::BinaryArchive,
        "1.2.0",
    );

    let list = ProviderListViewModel::from_parts(
        std::slice::from_ref(&runtime),
        std::slice::from_ref(&record),
        &[],
        false,
        None,
    );
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].id, "mock-acp");
    assert_eq!(list.rows[0].kind, "acp");
    assert!(list.rows[0].enabled);
    assert_eq!(list.rows[0].status, "installed");
    assert!(list.rows[0].runtime.is_some());

    let detail = ProviderDetailViewModel::from_parts(
        "mock-acp".to_string(),
        Some(&record),
        Some(&runtime),
        None,
        Vec::new(),
    );
    assert!(detail.installed);
    assert_eq!(detail.driver, "mock-acp");
    assert_eq!(detail.kind, "acp");
    assert_eq!(detail.status, "installed");
}
