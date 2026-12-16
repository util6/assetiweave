use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputRenderer};

fn emit(renderer: &OutputRenderer, out: CommandOutput) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer.emit_to(out, &mut buf).expect("emit");
    String::from_utf8(buf).expect("utf8")
}

fn mount_view() -> SkillMountViewModel {
    SkillMountViewModel {
        action: "mount".to_string(),
        dry_run: false,
        enabled: true,
        requested_count: 1,
        updated_count: 1,
        error_count: 0,
        results: vec![SkillMountTargetView {
            profile_id: "custom-one".to_string(),
            profile_name: "Custom One".to_string(),
            requested_count: 1,
            updated_count: 1,
            error_count: 0,
            items: vec![SkillMountItemView {
                asset_id: "asset-1234567890".to_string(),
                asset_name: "alpha-skill".to_string(),
                source_id: "src-a".to_string(),
                source_name: "Alpha Source".to_string(),
                target_path: "/tmp/target/alpha-skill".to_string(),
                display_target_path: "~/target/alpha-skill".to_string(),
                state: "mounted".to_string(),
                mount_enabled: Some(true),
                linked_source: None,
                display_linked_source: None,
            }],
            errors: vec![],
        }],
        errors: vec![],
    }
}

#[test]
fn mount_table_renders_plan_table_not_json() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(&renderer, CommandOutput::structured(mount_view()));
    for header in ["Profile", "Skill", "State", "Mount", "Target Path"] {
        assert!(text.contains(header), "missing {header}:\n{text}");
    }
    assert!(text.contains("alpha-skill"));
    assert!(text.contains("Custom One"));
    assert!(text.contains("mounted"));
    assert!(text.contains("Requested: 1  Updated: 1  Errors: 0"));
    assert!(!text.contains("\"ok\""));
}

#[test]
fn mount_json_payload_carries_counts_and_targets() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit(&renderer, CommandOutput::structured(mount_view()));
    let json: Value = serde_json::from_str(&text).expect("json envelope");
    assert_eq!(json["ok"], true);
    let data = &json["data"];
    assert_eq!(data["action"], "mount");
    assert_eq!(data["requested_count"], 1);
    assert_eq!(data["updated_count"], 1);
    assert_eq!(data["error_count"], 0);
    assert_eq!(data["results"][0]["profile_id"], "custom-one");
    assert_eq!(data["results"][0]["items"][0]["asset_name"], "alpha-skill");
    assert_eq!(data["results"][0]["items"][0]["state"], "mounted");
}

#[test]
fn partial_failure_returns_error_with_structured_details() {
    let mut view = mount_view();
    view.error_count = 1;
    view.updated_count = 0;
    view.results[0].errors.push(SkillActionErrorView {
        asset_id: "asset-1234567890".to_string(),
        asset_name: Some("alpha-skill".to_string()),
        message: "target is occupied".to_string(),
    });
    let error = view.failure_error().expect("partial failure error");
    assert_eq!(error.code, "PARTIAL_FAILURE");
    assert!(error.message.contains("1 error(s)"));
    let details = error.details.expect("details");
    assert_eq!(details["error_count"], 1);
    assert_eq!(
        details["results"][0]["errors"][0]["message"],
        "target is occupied"
    );

    let clean = mount_view();
    assert!(clean.failure_error().is_none());
}

#[test]
fn group_mount_table_lists_groups_and_profile_rows() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let view = SkillGroupMountViewModel {
        action: "group_mount".to_string(),
        dry_run: true,
        enabled: true,
        group_ids: vec!["grp-1".to_string()],
        groups: vec![SkillGroupSummaryView {
            group_id: "grp-1".to_string(),
            group_name: "Writing Kit".to_string(),
            member_count: 2,
        }],
        requested_count: 2,
        updated_count: 0,
        error_count: 0,
        results: vec![SkillMountTargetView {
            profile_id: "custom-one".to_string(),
            profile_name: "Custom One".to_string(),
            requested_count: 2,
            updated_count: 0,
            error_count: 0,
            items: vec![SkillMountItemView {
                asset_id: "asset-1234567890".to_string(),
                asset_name: "alpha-skill".to_string(),
                source_id: String::new(),
                source_name: String::new(),
                target_path: "/tmp/target/alpha-skill".to_string(),
                display_target_path: "~/target/alpha-skill".to_string(),
                state: "not_mounted".to_string(),
                mount_enabled: None,
                linked_source: None,
                display_linked_source: None,
            }],
            errors: vec![],
        }],
        errors: vec![],
    };
    let text = emit(&renderer, CommandOutput::structured(view));
    assert!(text.contains("Group mount plan (dry-run)"));
    assert!(text.contains("Writing Kit (grp-1, 2 members)"));
    assert!(text.contains("not_mounted"));
    assert!(text.contains("preview"));
    assert!(!text.contains("\"ok\""));
}

#[test]
fn backup_and_delete_views_render_tables_without_json() {
    let table = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let backup = SkillBackupViewModel {
        requested_count: 1,
        backed_up_count: 1,
        items: vec![SkillBackupItemView {
            requested_ref: "alpha-skill".to_string(),
            asset_id: "asset-1234567890".to_string(),
            name: "alpha-skill".to_string(),
            source_id: "src-a".to_string(),
            source_name: "Alpha Source".to_string(),
            display_path: "~/skills/alpha-skill".to_string(),
            backup_state: Some("backed_up".to_string()),
            display_backup_path: Some("~/backup/alpha-skill".to_string()),
        }],
    };
    let text = emit(&table, CommandOutput::structured(backup));
    for header in ["Name", "ID", "Source", "Display Path", "Backup State"] {
        assert!(text.contains(header), "missing {header}:\n{text}");
    }
    assert!(text.contains("Requested: 1  Backed up: 1"));
    assert!(!text.contains("\"ok\""));

    let delete = SkillDeleteViewModel {
        dry_run: true,
        deleted: false,
        asset_id: "asset-1234567890".to_string(),
        asset_name: "alpha-skill".to_string(),
        source_id: "src-lib".to_string(),
        source_name: "Library".to_string(),
        display_path: "~/library/alpha-skill".to_string(),
        unmount: false,
        enabled_mounts: vec![],
    };
    let text = emit(&table, CommandOutput::structured(delete.clone()));
    assert!(text.contains("Delete plan (dry-run)"));
    assert!(text.contains("Enabled Mounts: 0"));
    assert!(!text.contains("\"ok\""));

    let json = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit(&json, CommandOutput::structured(delete));
    let parsed: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(parsed["data"]["dry_run"], true);
    assert_eq!(parsed["data"]["deleted"], false);
    assert_eq!(parsed["data"]["asset_name"], "alpha-skill");
}
