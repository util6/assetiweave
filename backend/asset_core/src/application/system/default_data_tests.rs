use super::{
    default_app_shortcuts, default_navigation_model, default_profiles_from_catalog, default_sources,
};
use crate::backend::domain::TargetProfile;
use crate::backend::infrastructure::target_catalog::TargetCatalog;

fn default_profiles() -> Vec<TargetProfile> {
    let catalog = TargetCatalog::builtin_for_tests().expect("builtin target descriptors");
    default_profiles_from_catalog(&catalog)
}

#[test]
fn memory_is_an_independent_default_navigation_module() {
    let navigation = default_navigation_model();
    let memory = navigation
        .header_tabs
        .iter()
        .find(|tab| tab.id == "memory")
        .expect("memory header tab");

    assert_eq!(memory.asset_kind, None);
    assert_eq!(
        navigation.sub_nav_items["memory"]
            .iter()
            .map(|item| item.route_key.as_str())
            .collect::<Vec<_>>(),
        vec!["memory.recent", "memory.recall"]
    );
}

#[test]
fn opencode_default_profile_uses_portable_home_anchor() {
    let profile = default_profiles()
        .into_iter()
        .find(|profile| profile.id == "opencode")
        .expect("opencode profile");

    assert_eq!(profile.target_paths, vec!["~/.config/opencode/skills"]);
}

#[test]
fn cursor_default_profile_uses_portable_home_anchor() {
    let profile = default_profiles()
        .into_iter()
        .find(|profile| profile.id == "cursor")
        .expect("cursor profile");

    assert_eq!(profile.target_paths, vec!["~/.cursor/skills"]);
}

#[test]
fn every_builtin_app_icon_has_a_profile_and_shortcut() {
    let builtin_app_ids = [
        "antigravity",
        "claude",
        "codebuddy",
        "codex",
        "cursor",
        "gemini",
        "hermes",
        "kiro",
        "openclaw",
        "opencode",
        "qoder",
        "workbuddy",
        "zcode",
    ];
    let profiles = default_profiles();
    let shortcuts = default_app_shortcuts();

    for app_id in builtin_app_ids {
        assert!(
            profiles.iter().any(|profile| profile.id == app_id),
            "missing profile: {app_id}"
        );
        assert!(
            shortcuts.iter().any(|shortcut| shortcut.0 == app_id),
            "missing shortcut: {app_id}"
        );
    }
}

#[test]
fn default_shortcuts_match_the_previous_seed_guide() {
    assert_eq!(
        default_app_shortcuts(),
        vec![
            ("claude", "app:claude", "#d97757", true),
            ("codex", "app:codex", "#10b981", true),
            ("gemini", "app:gemini", "#8e75b2", true),
            ("opencode", "app:opencode", "#6366f1", true),
            ("cursor", "app:cursor", "#94a3b8", true),
            ("antigravity", "app:antigravity", "#a78bfa", false),
            ("openclaw", "app:openclaw", "#f43f5e", false),
            ("kiro", "app:kiro", "#0ea5e9", false),
            ("zcode", "app:zcode", "#f59e0b", false),
            ("qoder", "app:qoder", "#14b8a6", false),
            ("hermes", "app:hermes", "#f97316", false),
            ("codebuddy", "app:codebuddy", "#6c4dff", false),
            ("workbuddy", "app:workbuddy", "#2b66ff", false),
            ("custom", "+", "#8c909f", false),
        ]
    );
}

#[test]
fn web_only_brands_never_enter_the_default_guide() {
    let shortcuts = default_app_shortcuts();
    assert!(!shortcuts.iter().any(|shortcut| shortcut.0 == "chatgpt"));
    assert!(!shortcuts.iter().any(|shortcut| shortcut.0 == "qwen"));
    assert!(!super::is_default_app_profile_id("chatgpt"));
    assert!(!super::is_default_app_profile_id("qwen"));
}

#[test]
fn default_sources_include_library_and_agents() {
    let sources = default_sources();
    let library = sources
        .iter()
        .find(|source| source.id == "assetiweave-library-skills")
        .expect("default skill library source");
    assert_eq!(library.root_path, "~/.assetiweave/skills");
    assert!(library.exclude_globs.contains(&"**/.system/**".to_string()));

    let codex = sources
        .iter()
        .find(|source| source.id == "codex-skills")
        .expect("codex source");
    assert_eq!(codex.root_path, "~/.codex/skills");

    let agents = default_sources()
        .into_iter()
        .find(|source| source.id == "agents-skills")
        .expect("agents source");
    assert!(!agents.root_path.is_empty());
}

#[test]
fn system_skill_source_is_present() {
    let system_source = default_sources()
        .into_iter()
        .find(|source| source.id == "assetiweave-system-skills")
        .expect("system Skill source");
    assert_eq!(system_source.root_path, "~/.assetiweave/skills/.system");
}

#[test]
fn active_default_sources_retains_library_and_system_sources() {
    let active = super::active_default_sources();
    assert!(active.iter().any(|s| s.id == "assetiweave-system-skills"));
    assert!(active.iter().any(|s| s.id == "assetiweave-library-skills"));
}
