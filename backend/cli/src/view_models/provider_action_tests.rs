//! 安装/升级/卸载/启停/探活/模型清单的双模式契约（#381）。

use super::*;
use crate::view_models::provider::test_support::{instance, managed_runtime, model, snapshot};
use agent_contracts::{DriverKind, ProviderHealthState};
use agent_providers::RuntimeForm;

fn render_human<T: Renderable>(view: &T) -> String {
    let ctx = OutputContext::new(crate::args::OutputFormat::Table, false, false);
    let mut buffer: Vec<u8> = Vec::new();
    view.render_human(&mut buffer, &ctx).expect("render");
    String::from_utf8(buffer).expect("utf8")
}

fn install_plan_preview() -> ProviderInstallViewModel {
    ProviderInstallViewModel {
        action: PlanAction::Install,
        applied: false,
        id: "mock-acp".to_string(),
        driver: "mock-acp".to_string(),
        version: "1.2.0".to_string(),
        distribution: "binary".to_string(),
        source: Some("https://127.0.0.1:9/mock-acp.tgz".to_string()),
        preview_token: "0123456789abcdef".to_string(),
        runtime: None,
    }
}

#[test]
fn install_preview_never_claims_a_write() {
    let view = install_plan_preview();
    let json = view.to_json_data();
    assert_eq!(json["dryRun"], true);
    assert_eq!(json["applied"], false);
    assert!(json["runtime"].is_null());

    let text = render_human(&view);
    assert!(text.contains("Provider install plan (dry run)"), "{text}");
    assert!(text.contains("Preview token 0123456789abcdef"), "{text}");
    assert!(
        text.contains("aiwc provider install mock-acp --yes --preview-token 0123456789abcdef"),
        "{text}"
    );
}

#[test]
fn applied_install_reports_the_persisted_runtime() {
    let runtime = managed_runtime(
        DriverKind::Custom("mock-acp".to_string()),
        RuntimeForm::BinaryArchive,
        "1.2.0",
    );
    let view = ProviderInstallViewModel {
        action: PlanAction::Upgrade,
        applied: true,
        id: "mock-acp".to_string(),
        driver: "mock-acp".to_string(),
        version: "1.2.0".to_string(),
        distribution: "binary".to_string(),
        source: None,
        preview_token: "token".to_string(),
        runtime: Some(ProviderRuntimeView::from_record(&runtime)),
    };
    let json = view.to_json_data();
    assert_eq!(json["dryRun"], false);
    assert_eq!(json["runtime"]["form"], "binary");
    let text = render_human(&view);
    assert!(
        text.contains("Upgraded provider runtime `mock-acp` 1.2.0"),
        "{text}"
    );
    assert!(text.contains("aiwc provider check mock-acp"), "{text}");
}

#[test]
fn uninstall_preview_lists_scope_and_token() {
    let view = ProviderUninstallViewModel {
        applied: false,
        id: "mock-acp".to_string(),
        driver: "mock-acp".to_string(),
        managed_dir: Some("@local-data/runtimes/1.2.0".to_string()),
        enabled_instances: 0,
        preview_token: "feed".to_string(),
    };
    let text = render_human(&view);
    assert!(text.contains("Provider uninstall plan (dry run)"), "{text}");
    assert!(text.contains("Enabled instances 0"), "{text}");
    let json = view.to_json_data();
    assert_eq!(json["action"], "uninstall");
    assert_eq!(json["enabledInstances"], 0);
}

#[test]
fn uninstall_applied_reports_the_removal() {
    let view = ProviderUninstallViewModel {
        applied: true,
        id: "mock-acp".to_string(),
        driver: "mock-acp".to_string(),
        managed_dir: Some("@local-data/runtimes/1.2.0".to_string()),
        enabled_instances: 0,
        preview_token: "feed".to_string(),
    };
    let text = render_human(&view);
    assert!(
        text.contains("Removed provider runtime `mock-acp`"),
        "{text}"
    );
    assert_eq!(view.to_json_data()["dryRun"], false);
}

#[test]
fn toggle_view_reports_the_persisted_state() {
    let record = instance("claude", DriverKind::Claude, false);
    let status = snapshot(
        record.instance_id().as_str(),
        DriverKind::Claude,
        ProviderHealthState::Disabled,
        false,
    );
    let view = ProviderToggleViewModel::from_status(&status);
    let json = view.to_json_data();
    assert_eq!(json["enabled"], false);
    assert_eq!(json["status"], "disabled");
    let text = render_human(&view);
    assert!(
        text.contains("Disabled provider instance `claude`"),
        "{text}"
    );
    assert!(text.contains("aiwc provider inspect claude"), "{text}");
}

#[test]
fn check_reports_every_probe_and_counts_ready_rows() {
    let ready = snapshot(
        "claude",
        DriverKind::Claude,
        ProviderHealthState::Ready,
        true,
    );
    let broken = snapshot("codex", DriverKind::Codex, ProviderHealthState::Error, true);
    let view = ProviderCheckViewModel::from_snapshots("active", &[ready, broken]);
    let json = view.to_json_data();
    assert_eq!(json["checked"], 2);
    assert_eq!(json["healthy"], 1);
    assert_eq!(json["mode"], "active");
    let text = render_human(&view);
    assert!(text.contains("Healthy: 1/2"), "{text}");
}

#[test]
fn empty_check_is_a_calm_report() {
    let view = ProviderCheckViewModel::from_snapshots("deep", &[]);
    let text = render_human(&view);
    assert!(text.contains("No provider instances to probe."), "{text}");
    assert_eq!(view.to_json_data()["checked"], 0);
    assert_eq!(view.to_json_data()["mode"], "deep");
}

#[test]
fn models_view_is_stable_and_actionable() {
    let view = ProviderModelsViewModel::from_parts_with_status(
        "claude".to_string(),
        &DriverKind::Claude,
        "probe",
        "connected",
        false,
        vec![model("demo-model")],
    );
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
            "connectivity",
            "count",
            "driver",
            "id",
            "models",
            "modelsRetained",
            "source"
        ]
    );
    assert_eq!(json["source"], "probe");
    assert_eq!(json["connectivity"], "connected");
    assert_eq!(json["modelsRetained"], false);
    let text = render_human(&view);
    assert!(
        text.contains("Total: 1 models (source: probe, connectivity: connected)"),
        "{text}"
    );
    assert!(text.contains("aiwc provider inspect claude"), "{text}");
}

#[test]
fn models_view_without_a_catalog_suggests_a_refresh() {
    let view = ProviderModelsViewModel::from_parts(
        "claude".to_string(),
        &DriverKind::Claude,
        "cache",
        vec![],
    );
    let text = render_human(&view);
    assert!(
        text.contains("aiwc provider models claude --refresh"),
        "{text}"
    );
}
