use std::borrow::Cow;

use super::*;

#[test]
fn rewrites_the_legacy_github_prefix() {
    assert_eq!(
        normalize_plugin_id("io.github.util6.antigravity-session"),
        "com.assetiweave.antigravity-session"
    );
    assert_eq!(
        normalize_plugin_id("io.github.util6.claude_code"),
        "com.assetiweave.claude_code"
    );
}

#[test]
fn rewrites_a_bare_legacy_id() {
    assert_eq!(normalize_plugin_id("io.github.util6"), "com.assetiweave");
}

#[test]
fn normalization_is_idempotent() {
    for raw in [
        "io.github.util6.antigravity-session",
        "io.github.util6",
        "com.assetiweave.antigravity-session",
        "com.third-party.plugin",
        "io.github.someone-else.plugin",
        "  io.github.util6.spaced  ",
    ] {
        let once = normalize_plugin_id(raw);
        let twice = normalize_plugin_id(&once);
        assert_eq!(once, twice, "normalization must be idempotent for `{raw}`");
    }
}

#[test]
fn leaves_foreign_and_already_branded_ids_untouched() {
    for raw in [
        "com.assetiweave.antigravity-session",
        "com.third-party.plugin",
        "io.github.someone-else.plugin",
        "io.githubx.util6.plugin",
        "",
    ] {
        assert_eq!(normalize_plugin_id(raw), raw, "`{raw}` must pass through");
    }
}

#[test]
fn only_rewrites_the_prefix_never_a_substring() {
    assert_eq!(
        normalize_plugin_id("com.example.io.github.util6.plugin"),
        "com.example.io.github.util6.plugin"
    );
    assert_eq!(
        normalize_plugin_id("io.github.util6io.github.util6.plugin"),
        "io.github.util6io.github.util6.plugin",
        "a legacy prefix not followed by `.` belongs to another publisher"
    );
}

#[test]
fn trims_surrounding_whitespace() {
    assert_eq!(
        normalize_plugin_id("  io.github.util6.agent  "),
        "com.assetiweave.agent"
    );
    assert_eq!(
        normalize_plugin_id(" com.assetiweave.agent "),
        "com.assetiweave.agent"
    );
}

#[test]
fn borrows_when_no_rewrite_is_needed() {
    assert!(matches!(
        normalize_plugin_id("com.assetiweave.agent"),
        Cow::Borrowed(_)
    ));
    assert!(matches!(
        normalize_plugin_id("io.github.util6.agent"),
        Cow::Owned(_)
    ));
}

#[test]
fn detects_legacy_ids_by_prefix_only() {
    assert!(is_legacy_brand_id("io.github.util6.agent"));
    assert!(is_legacy_brand_id("io.github.util6"));
    assert!(!is_legacy_brand_id("io.github.util6x.agent"));
    assert!(!is_legacy_brand_id("com.assetiweave.agent"));
    assert!(!is_legacy_brand_id("  io.github.util6.agent  "));
}

#[test]
fn exposes_the_exact_prefixes_for_sql_and_directory_rewrites() {
    assert_eq!(LEGACY_ID_PREFIX, "io.github.util6.");
    assert_eq!(BRAND_ID_PREFIX, "com.assetiweave.");
    assert_eq!(
        format!("{LEGACY_ID_PREFIX}agent"),
        "io.github.util6.agent",
        "the SQL migration and on-disk rename reuse these constants verbatim"
    );
}
