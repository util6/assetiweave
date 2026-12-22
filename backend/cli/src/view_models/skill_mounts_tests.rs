use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputContext, OutputRenderer};
use asset_service::skills::PhysicalMountStateDto;

fn status(
    state: PhysicalMountStateDto,
    linked: Option<&str>,
    display: Option<&str>,
) -> AssetMountStatus {
    AssetMountStatus {
        asset_id: "asset-alpha-123456".to_string(),
        profile_id: "custom-one".to_string(),
        target_dir: "/tmp/target-custom-one".to_string(),
        target_path: "/tmp/target-custom-one/alpha-skill".to_string(),
        display_target_dir: "~/target-custom-one".to_string(),
        display_target_path: "~/target-custom-one/alpha-skill".to_string(),
        display_linked_source: display.map(str::to_string),
        state,
        linked_source: linked.map(str::to_string),
        drift_reason: None,
    }
}

fn sample_view() -> SkillMountsViewModel {
    let mounted = SkillMountStatusRow::from_parts(
        &status(
            PhysicalMountStateDto::Mounted,
            Some("/abs/src/alpha-skill"),
            Some("~/src/alpha-skill"),
        ),
        "alpha-skill".to_string(),
        "src-local".to_string(),
        "Local Source".to_string(),
        "Custom One",
    );
    let conflict = SkillMountStatusRow::from_parts(
        &AssetMountStatus {
            asset_id: "asset-beta-123456".to_string(),
            profile_id: "custom-one".to_string(),
            target_dir: "/tmp/target-custom-one".to_string(),
            target_path: "/tmp/target-custom-one/beta-skill".to_string(),
            display_target_dir: "~/target-custom-one".to_string(),
            display_target_path: "~/target-custom-one/beta-skill".to_string(),
            display_linked_source: None,
            state: PhysicalMountStateDto::Conflict,
            linked_source: None,
            drift_reason: None,
        },
        "beta-skill".to_string(),
        "src-local".to_string(),
        "Local Source".to_string(),
        "Custom One",
    );
    SkillMountsViewModel {
        rows: vec![mounted, conflict],
    }
}

fn emit(renderer: &OutputRenderer, out: CommandOutput) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer.emit_to(out, &mut buf).expect("emit output");
    String::from_utf8(buf).expect("utf8")
}

#[test]
fn mounts_table_renders_states_and_issue_summary_without_json() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(&renderer, CommandOutput::structured(sample_view()));
    for needle in [
        "Profile",
        "Skill",
        "State",
        "Target Path",
        "Linked Source",
        "Custom One (custom-one)",
        "alpha-skill",
        "beta-skill",
        "mounted",
        "conflict",
        "~/target-custom-one/alpha-skill",
        "~/src/alpha-skill",
        "Total: 2 mount statuses",
        "(1 issues)",
    ] {
        assert!(text.contains(needle), "missing '{needle}' in:\n{text}");
    }
    assert!(
        !text.contains("\"ok\""),
        "table must not dump json:\n{text}"
    );
}

#[test]
fn mounts_table_empty_state_is_explicit() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(
        &renderer,
        CommandOutput::structured(SkillMountsViewModel { rows: vec![] }),
    );
    assert!(text.contains("No mount statuses found."), "{text}");
}

#[test]
fn mounts_json_is_stable_array_envelope() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit(&renderer, CommandOutput::structured(sample_view()));
    let json: Value = serde_json::from_str(&text).expect("json envelope");
    assert_eq!(json["ok"], true);
    let rows = json["data"].as_array().expect("data array");
    assert_eq!(rows.len(), 2);
    let mounted = &rows[0];
    assert_eq!(mounted["asset_id"], "asset-alpha-123456");
    assert_eq!(mounted["skill_name"], "alpha-skill");
    assert_eq!(mounted["source_name"], "Local Source");
    assert_eq!(mounted["profile_id"], "custom-one");
    assert_eq!(mounted["profile_name"], "Custom One");
    assert_eq!(mounted["state"], "mounted");
    assert_eq!(mounted["target_path"], "/tmp/target-custom-one/alpha-skill");
    assert_eq!(mounted["display_target_dir"], "~/target-custom-one");
    assert_eq!(
        mounted["display_target_path"],
        "~/target-custom-one/alpha-skill"
    );
    assert_eq!(mounted["linked_source"], "/abs/src/alpha-skill");
    assert_eq!(mounted["display_linked_source"], "~/src/alpha-skill");
    let conflict = &rows[1];
    assert_eq!(conflict["state"], "conflict");
    assert!(
        conflict.get("display_linked_source").is_some(),
        "stable field must exist even when null: {conflict}"
    );
    assert!(conflict["display_linked_source"].is_null());
}
