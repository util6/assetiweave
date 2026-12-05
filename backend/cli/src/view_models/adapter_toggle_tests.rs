use super::*;
use crate::args::OutputFormat;
use crate::render::core::{OutputContext, Renderable};

fn fixture(enabled: bool) -> AdapterToggleViewModel {
    AdapterToggleViewModel {
        adapter_id: "claude-code".to_string(),
        enabled,
        plugin_id: "com.assetiweave.claude-code".to_string(),
        source: "sqlite".to_string(),
    }
}

fn render_human(view: &AdapterToggleViewModel) -> String {
    let mut buffer: Vec<u8> = Vec::new();
    view.render_human(
        &mut buffer,
        &OutputContext::new(OutputFormat::Table, false, false),
    )
    .expect("render human");
    String::from_utf8(buffer).expect("utf-8")
}

#[test]
fn json_payload_is_exactly_the_four_stable_fields() {
    let data = fixture(true).to_json_data();
    let object = data.as_object().expect("json object");
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["adapterId", "enabled", "pluginId", "source"],
        "no ghost fields in the machine contract"
    );
    assert_eq!(data["adapterId"], "claude-code");
    assert_eq!(data["enabled"], true);
    assert_eq!(data["source"], "sqlite");
    assert_eq!(data["pluginId"], "com.assetiweave.claude-code");
}

#[test]
fn human_confirmation_and_hint_follow_the_effective_state() {
    let enabled = render_human(&fixture(true));
    assert!(
        enabled.contains("Enabled conversation adapter `claude-code`"),
        "{enabled}"
    );
    assert!(
        enabled.contains("plugin: com.assetiweave.claude-code, source: sqlite"),
        "{enabled}"
    );
    assert!(
        enabled.contains("aiwc conversation sync --adapter claude-code"),
        "enable should point at the verification command: {enabled}"
    );

    let disabled = render_human(&fixture(false));
    assert!(
        disabled.contains("Disabled conversation adapter `claude-code`"),
        "{disabled}"
    );
    assert!(
        disabled.contains("aiwc conversation adapter inspect claude-code"),
        "disable should not suggest syncing a disabled adapter: {disabled}"
    );
    assert!(
        !disabled.contains("aiwc conversation sync --adapter"),
        "{disabled}"
    );
}
