use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputContext, OutputRenderer};
use asset_service::skills::{AssetMountStatus, PhysicalMountStateDto};

fn sample_view(applied: bool) -> SkillGroupSwitchViewModel {
    let status = AssetMountStatus {
        asset_id: "asset-beta-123456".to_string(),
        profile_id: "custom-one".to_string(),
        target_dir: "/tmp/target-custom-one".to_string(),
        target_path: "/tmp/target-custom-one/beta-skill".to_string(),
        display_target_dir: "~/target-custom-one".to_string(),
        display_target_path: "~/target-custom-one/beta-skill".to_string(),
        display_linked_source: Some("~/src/beta-skill".to_string()),
        state: PhysicalMountStateDto::Mounted,
        linked_source: Some("/abs/src/beta-skill".to_string()),
        drift_reason: None,
    };
    SkillGroupSwitchViewModel {
        action: "group_switch".to_string(),
        dry_run: !applied,
        applied,
        profile_id: "custom-one".to_string(),
        profile_name: "Custom One".to_string(),
        group_ids: vec!["grp-one".to_string()],
        groups: vec![SkillGroupSummaryView {
            group_id: "grp-one".to_string(),
            group_name: "Group One".to_string(),
            member_count: 2,
        }],
        selected_skill_ids: vec![
            "asset-alpha-123456".to_string(),
            "asset-beta-123456".to_string(),
        ],
        keep: vec![SkillGroupSwitchItemView {
            asset_id: "asset-alpha-123456".to_string(),
            name: "alpha-skill".to_string(),
        }],
        mount: vec![SkillGroupSwitchItemView {
            asset_id: "asset-beta-123456".to_string(),
            name: "beta-skill".to_string(),
        }],
        unmount: vec![SkillGroupSwitchItemView {
            asset_id: "asset-gamma-123456".to_string(),
            name: "gamma-skill".to_string(),
        }],
        skipped: vec![SkillGroupSwitchSkippedView {
            asset_id: "asset-delta-123456".to_string(),
            name: "delta-skill".to_string(),
            reason: "target path is occupied: /tmp/target/delta-skill".to_string(),
        }],
        keep_count: 1,
        mount_count: 1,
        unmount_count: 1,
        skipped_count: 1,
        statuses: if applied {
            vec![SkillMountStatusRow::from_parts(
                &status,
                "beta-skill".to_string(),
                "src-local".to_string(),
                "Local Source".to_string(),
                "Custom One",
            )]
        } else {
            vec![]
        },
        errors: vec![],
        error_count: 0,
    }
}

fn emit(renderer: &OutputRenderer, out: CommandOutput) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer.emit_to(out, &mut buf).expect("emit output");
    String::from_utf8(buf).expect("utf8")
}

#[test]
fn switch_plan_table_renders_changes_counts_and_hint_without_json() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(&renderer, CommandOutput::structured(sample_view(false)));
    for needle in [
        "Group switch plan",
        "Profile: Custom One (custom-one)",
        "Groups: Group One (grp-one, 2 members)",
        "Action",
        "Skill",
        "Asset ID",
        "Reason",
        "keep",
        "mount",
        "unmount",
        "skipped",
        "alpha-skill",
        "beta-skill",
        "gamma-skill",
        "delta-skill",
        "occupied",
        "Keep: 1  Mount: 1  Unmount: 1  Skipped: 1",
        "--yes",
    ] {
        assert!(text.contains(needle), "missing '{needle}' in:\n{text}");
    }
    assert!(
        !text.contains("\"ok\""),
        "table must not dump json:\n{text}"
    );
}

#[test]
fn switch_result_table_reports_applied_summary() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(&renderer, CommandOutput::structured(sample_view(true)));
    assert!(text.contains("Group switch result"), "{text}");
    assert!(
        text.contains("Keep: 1  Mount: 1  Unmount: 1  Skipped: 1"),
        "{text}"
    );
    assert!(!text.contains("apply this switch plan"), "{text}");
    assert!(!text.contains("\"ok\""), "{text}");
}

#[test]
fn switch_json_envelope_carries_plan_counts_and_statuses() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit(&renderer, CommandOutput::structured(sample_view(true)));
    let json: Value = serde_json::from_str(&text).expect("json envelope");
    assert_eq!(json["ok"], true);
    let data = &json["data"];
    assert_eq!(data["action"], "group_switch");
    assert_eq!(data["dry_run"], false);
    assert_eq!(data["applied"], true);
    assert_eq!(data["profile_id"], "custom-one");
    assert_eq!(data["profile_name"], "Custom One");
    assert_eq!(data["group_ids"], serde_json::json!(["grp-one"]));
    assert_eq!(data["selected_skill_ids"].as_array().unwrap().len(), 2);
    assert_eq!(data["keep"][0]["asset_id"], "asset-alpha-123456");
    assert_eq!(data["mount"][0]["name"], "beta-skill");
    assert_eq!(data["unmount"][0]["name"], "gamma-skill");
    assert_eq!(
        data["skipped"][0]["reason"],
        "target path is occupied: /tmp/target/delta-skill"
    );
    assert_eq!(data["keep_count"], 1);
    assert_eq!(data["mount_count"], 1);
    assert_eq!(data["unmount_count"], 1);
    assert_eq!(data["skipped_count"], 1);
    assert_eq!(data["error_count"], 0);
    assert_eq!(data["statuses"][0]["skill_name"], "beta-skill");
    assert_eq!(data["statuses"][0]["state"], "mounted");

    let preview = emit(&renderer, CommandOutput::structured(sample_view(false)));
    let preview_json: Value = serde_json::from_str(&preview).expect("preview json");
    assert_eq!(preview_json["data"]["dry_run"], true);
    assert_eq!(preview_json["data"]["applied"], false);
    assert!(preview_json["data"]["statuses"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn switch_failure_error_is_only_for_recorded_errors() {
    let clean = sample_view(true);
    assert!(clean.failure_error().is_none());

    let mut failed = sample_view(true);
    failed.error_count = 1;
    failed.errors.push(SkillActionErrorView {
        asset_id: "asset-beta-123456".to_string(),
        asset_name: Some("beta-skill".to_string()),
        message: "permission denied".to_string(),
    });
    let error = failed.failure_error().expect("partial failure error");
    assert_eq!(error.code, "PARTIAL_FAILURE");
    assert!(error.message.contains("1 error(s)"), "{}", error.message);
    assert!(error.message.contains("custom-one"), "{}", error.message);
    let details = error.details.expect("details");
    assert_eq!(details["error_count"], 1);
    assert_eq!(details["errors"][0]["asset_id"], "asset-beta-123456");
}
