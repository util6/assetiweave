//! `version` / `overview` 双模式样板的迁入级单测。

use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputContext, OutputRenderer};
use crate::view_models::{OverviewViewModel, VersionViewModel};

fn version_model() -> VersionViewModel {
    VersionViewModel {
        cli_version: "0.7.0".to_string(),
        engine_version: "0.7.0".to_string(),
        compatible: true,
        capabilities: vec!["conversation".to_string()],
    }
}

fn overview_model() -> OverviewViewModel {
    OverviewViewModel {
        source_count: 2,
        asset_count: 7,
        profile_count: 3,
        last_scan_status: "success".to_string(),
    }
}

fn emit_text(renderer: &OutputRenderer, out: CommandOutput) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer.emit_to(out, &mut buf).expect("emit");
    String::from_utf8(buf).expect("utf8")
}

#[test]
fn version_table_lists_all_components() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit_text(&renderer, CommandOutput::structured(version_model()));

    assert!(text.contains("CLI Native Binary"));
    assert!(text.contains("0.7.0"));
    assert!(text.contains("Backend Core"));
    assert!(text.contains("Runtime Compatibility"));
    assert!(text.contains("OK (In-Process)"));
    assert!(!text.contains('\u{1b}'), "no ANSI without colour");
}

#[test]
fn version_table_marks_incompatible_runtime() {
    let mut model = version_model();
    model.compatible = false;
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit_text(&renderer, CommandOutput::structured(model));

    assert!(text.contains("Incompatible"));
    assert!(!text.contains("OK (In-Process)"));
}

#[test]
fn version_json_payload_matches_legacy_envelope_fields() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit_text(&renderer, CommandOutput::structured(version_model()));
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();

    assert_eq!(parsed["ok"], serde_json::json!(true));
    assert_eq!(parsed["data"]["cli_version"], serde_json::json!("0.7.0"));
    assert_eq!(parsed["data"]["engine_version"], serde_json::json!("0.7.0"));
    assert_eq!(parsed["data"]["compatible"], serde_json::json!(true));
    assert_eq!(
        parsed["data"]["capabilities"],
        serde_json::json!(["conversation"])
    );
}

#[test]
fn overview_table_lists_metrics() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit_text(&renderer, CommandOutput::structured(overview_model()));

    assert!(text.contains("Registered Sources"));
    assert!(text.contains("Indexed Assets"));
    assert!(text.contains("Target Profiles"));
    assert!(text.contains("Last Scan Status"));
    assert!(text.contains("success"));
}

#[test]
fn overview_json_payload_matches_legacy_envelope_fields() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit_text(&renderer, CommandOutput::structured(overview_model()));
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();

    assert_eq!(parsed["ok"], serde_json::json!(true));
    assert_eq!(parsed["data"]["source_count"], serde_json::json!(2));
    assert_eq!(parsed["data"]["asset_count"], serde_json::json!(7));
    assert_eq!(parsed["data"]["profile_count"], serde_json::json!(3));
    assert_eq!(
        parsed["data"]["last_scan_status"],
        serde_json::json!("success")
    );
}

#[test]
fn to_json_data_is_self_serialising() {
    let model = version_model();
    let value = model.to_json_data();
    assert_eq!(value["cli_version"], serde_json::json!("0.7.0"));
}
