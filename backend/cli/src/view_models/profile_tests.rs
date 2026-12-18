use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputRenderer};

fn model() -> ProfileListViewModel {
    ProfileListViewModel {
        rows: vec![
            ProfileListRow {
                id: "codex".to_string(),
                name: "Codex".to_string(),
                app_kind: Some("codex".to_string()),
                scope: "global".to_string(),
                workspace_root: None,
                enabled: true,
                deployment_strategy: "symlink_to_source".to_string(),
                manifest_path: None,
                projection_path: None,
                display_target_paths: vec!["~/.codex/skills".to_string()],
                mounted_skill_count: 2,
            },
            ProfileListRow {
                id: "custom-team".to_string(),
                name: "Team Custom".to_string(),
                app_kind: Some("custom".to_string()),
                scope: "global".to_string(),
                workspace_root: None,
                enabled: false,
                deployment_strategy: "copy_to_target".to_string(),
                manifest_path: None,
                projection_path: None,
                display_target_paths: vec!["~/team/skills".to_string()],
                mounted_skill_count: 0,
            },
        ],
    }
}

fn emit(renderer: &OutputRenderer, out: CommandOutput) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer.emit_to(out, &mut buf).expect("emit");
    String::from_utf8(buf).expect("utf8")
}

#[test]
fn table_renders_profiles_and_paths() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(&renderer, CommandOutput::structured(model()));
    assert!(text.contains("Profile ID"));
    assert!(text.contains("Deployment Strategy"));
    assert!(text.contains("Display Target Paths"));
    assert!(text.contains("Mounted Skills"));
    assert!(text.contains("codex"));
    assert!(text.contains("symlink_to_source"));
    assert!(text.contains("~/.codex/skills"));
    assert!(text.contains("custom-team"));
    assert!(text.contains("disabled"));
    assert!(text.contains("Total: 2 target profiles"));
    assert!(!text.contains("\"ok\""));
}

#[test]
fn json_data_is_array_of_profiles() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let text = emit(&renderer, CommandOutput::structured(model()));
    let json: Value = serde_json::from_str(&text).expect("json envelope");
    assert_eq!(json["ok"], true);
    let rows = json["data"].as_array().expect("data array");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], "codex");
    assert_eq!(rows[0]["app_kind"], "codex");
    assert_eq!(rows[0]["enabled"], true);
    assert_eq!(rows[0]["deployment_strategy"], "symlink_to_source");
    assert_eq!(rows[0]["display_target_paths"][0], "~/.codex/skills");
    assert_eq!(rows[0]["mounted_skill_count"], 2);
    assert_eq!(rows[1]["id"], "custom-team");
    assert_eq!(rows[1]["enabled"], false);
}
