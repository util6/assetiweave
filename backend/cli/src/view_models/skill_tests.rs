use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputRenderer};

fn row() -> SkillListRow {
    SkillListRow {
        id: "abcdef0123456789".to_string(),
        slug: "alpha-skill".to_string(),
        name: "alpha-skill".to_string(),
        invocation_mode: "auto".to_string(),
        source_id: "src-alpha".to_string(),
        source_name: "Alpha Source".to_string(),
        description: Some("Alpha description".to_string()),
        display_path: "~/skills/alpha-skill".to_string(),
        groups: vec![SkillGroupRefView {
            id: "grp-1".to_string(),
            name: "Writing Kit".to_string(),
        }],
        mounted_profiles: vec![SkillMountedProfileView {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            enabled: true,
        }],
    }
}

fn emit(renderer: &OutputRenderer, out: CommandOutput) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer.emit_to(out, &mut buf).expect("emit");
    String::from_utf8(buf).expect("utf8")
}

#[test]
fn table_renders_summary_columns_not_json() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let model = SkillListViewModel { rows: vec![row()] };
    let text = emit(&renderer, CommandOutput::structured(model));
    assert!(text.contains("Name"));
    assert!(text.contains("Source"));
    assert!(text.contains("Description"));
    assert!(text.contains("Groups"));
    assert!(text.contains("Mounts"));
    assert!(text.contains("alpha-skill"));
    assert!(text.contains("Alpha Source"));
    assert!(text.contains("Alpha description"));
    assert!(text.contains("Writing Kit"));
    assert!(text.contains("Codex"));
    assert!(text.contains("Total: 1 skills"));
    assert!(!text.contains("\"ok\""));
}

#[test]
fn table_reports_empty_catalog() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Table, false, false));
    let text = emit(
        &renderer,
        CommandOutput::structured(SkillListViewModel { rows: vec![] }),
    );
    assert!(text.contains("No skills found in the catalog."));
}

#[test]
fn json_data_is_array_of_stable_records() {
    let renderer = OutputRenderer::new(OutputContext::new(OutputFormat::Json, false, false));
    let model = SkillListViewModel { rows: vec![row()] };
    let text = emit(&renderer, CommandOutput::structured(model));
    let json: Value = serde_json::from_str(&text).expect("json envelope");
    assert_eq!(json["ok"], true);
    let rows = json["data"].as_array().expect("data array");
    assert_eq!(rows.len(), 1);
    let record = &rows[0];
    assert_eq!(record["id"], "abcdef0123456789");
    assert_eq!(record["name"], "alpha-skill");
    assert_eq!(record["source_id"], "src-alpha");
    assert_eq!(record["source_name"], "Alpha Source");
    assert_eq!(record["description"], "Alpha description");
    assert_eq!(record["display_path"], "~/skills/alpha-skill");
    assert_eq!(record["groups"][0]["id"], "grp-1");
    assert_eq!(record["groups"][0]["name"], "Writing Kit");
    assert_eq!(record["mounted_profiles"][0]["id"], "codex");
    assert_eq!(record["mounted_profiles"][0]["name"], "Codex");
    assert_eq!(record["mounted_profiles"][0]["enabled"], true);
}
