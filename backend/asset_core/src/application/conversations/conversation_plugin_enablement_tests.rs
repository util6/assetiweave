use super::*;
use plugin_manager::EnabledPlugins;

fn declared(ids: &[&str]) -> EnabledPlugins {
    let mut plugins = EnabledPlugins::new();
    for id in ids {
        plugins.enable(id).expect("enable fixture id");
    }
    plugins
}

#[test]
fn adapter_is_enabled_through_its_branded_package_id() {
    let mut bridge = BTreeMap::new();
    bridge.insert(
        "claude-code".to_string(),
        "com.assetiweave.claude-code-session".to_string(),
    );
    let enablement =
        PluginEnablement::new(declared(&["com.assetiweave.claude-code-session"]), bridge);

    assert!(enablement.is_adapter_enabled("claude-code"));
    assert!(!enablement.is_adapter_enabled("codex"));
}

#[test]
fn adapter_is_enabled_when_the_declaration_uses_the_adapter_id() {
    let enablement = PluginEnablement::new(declared(&["chatgpt-web"]), BTreeMap::new());

    assert!(enablement.is_adapter_enabled("chatgpt-web"));
}

#[test]
fn legacy_namespace_is_normalized_before_matching() {
    let mut bridge = BTreeMap::new();
    bridge.insert(
        "codex".to_string(),
        "com.assetiweave.codex-session".to_string(),
    );
    let enablement = PluginEnablement::new(declared(&["io.github.util6.codex-session"]), bridge);

    assert!(enablement.is_adapter_enabled("codex"));
}

#[test]
fn an_empty_declaration_disables_every_adapter() {
    let mut bridge = BTreeMap::new();
    bridge.insert(
        "codex".to_string(),
        "com.assetiweave.codex-session".to_string(),
    );
    let enablement = PluginEnablement::new(EnabledPlugins::new(), bridge);

    assert!(!enablement.is_adapter_enabled("codex"));
}
