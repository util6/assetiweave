use super::*;

#[test]
fn default_profile_ids_match_the_builtin_app_kinds() {
    let expected = [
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
    let mut actual = default_profile_ids();
    actual.sort_unstable();

    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 13);
    assert!(!is_default_profile_id("chatgpt"));
    assert!(!is_default_profile_id("qwen"));
    assert!(!is_default_profile_id("doubao"));
    assert!(!is_default_profile_id("custom"));
}

#[test]
fn normalize_app_kind_resolves_aliases_and_separator_variants() {
    assert_eq!(normalize_app_kind(" Claude_Code "), Some("claude"));
    assert_eq!(normalize_app_kind("CLAUDE-CODE"), Some("claude"));
    assert_eq!(normalize_app_kind("open_code"), Some("opencode"));
    assert_eq!(normalize_app_kind("open-claw"), Some("openclaw"));
    assert_eq!(normalize_app_kind("gemini-web"), Some("gemini"));
    assert_eq!(normalize_app_kind("chatgpt-web"), Some("chatgpt"));
    assert_eq!(normalize_app_kind("doubao-web"), Some("doubao"));
    assert_eq!(normalize_app_kind("tongyi"), Some("qwen"));
    assert_eq!(normalize_app_kind("work_buddy"), Some("workbuddy"));
    assert_eq!(normalize_app_kind("unknown-app"), None);
}

#[test]
fn workbuddy_stays_independent_from_codebuddy() {
    assert_eq!(normalize_app_kind("workbuddy"), Some("workbuddy"));
    assert_eq!(normalize_app_kind("work_buddy"), Some("workbuddy"));
    assert_ne!(normalize_app_kind("workbuddy"), Some("codebuddy"));
}

#[test]
fn display_name_returns_the_canonical_brand_name() {
    assert_eq!(display_name("claude-code"), Some("Claude Code"));
    assert_eq!(display_name("gemini-web"), Some("Gemini"));
    assert_eq!(display_name("chatgpt"), Some("ChatGPT"));
    assert_eq!(display_name("doubao-web"), Some("Doubao"));
    assert_eq!(display_name("work_buddy"), Some("WorkBuddy"));
    assert_eq!(display_name("nope"), None);
}

#[test]
fn default_shortcuts_preserve_the_previous_seed_order_and_skip_web_brands() {
    let shortcuts = default_app_shortcuts();
    let ids = shortcuts
        .iter()
        .map(|shortcut| shortcut.0)
        .collect::<Vec<_>>();

    assert_eq!(
        ids,
        vec![
            "claude",
            "codex",
            "gemini",
            "opencode",
            "cursor",
            "antigravity",
            "openclaw",
            "kiro",
            "zcode",
            "qoder",
            "hermes",
            "codebuddy",
            "workbuddy",
        ]
    );
    assert_eq!(shortcuts[0], ("claude", "app:claude", "#d97757", true));
    assert_eq!(
        shortcuts[5],
        ("antigravity", "app:antigravity", "#a78bfa", false)
    );
    assert!(!ids.contains(&"chatgpt"));
    assert!(!ids.contains(&"qwen"));
    assert!(!ids.contains(&"doubao"));
}
