use super::*;
use std::fs;
use uuid::Uuid;

#[test]
fn parses_bom_crlf_quoted_and_multiline_frontmatter() {
    let raw = "\u{feff}---\r\nname: \"Quoted: Skill\"\r\ndescription: >\r\n  First folded line\r\n  second folded line.\r\n\r\n  Second paragraph!\r\ndisable-model-invocation: true # manual trigger only\r\n---\r\n# Body Heading\r\nBody text\r\n";
    let parsed = parse_skill_frontmatter(raw);

    assert!(parsed.has_frontmatter);
    assert_eq!(parsed.name.as_deref(), Some("Quoted: Skill"));
    assert_eq!(
        parsed.description.as_deref(),
        Some("First folded line second folded line.\nSecond paragraph!")
    );
    assert_eq!(parsed.invocation_mode, SkillInvocationMode::ManualOnly);
}

#[test]
fn parses_literal_block_scalar_and_single_quotes() {
    let raw = "---\nname: 'it''s-a-skill'\ndescription: |\n  Line one.\n  Line two.\ndisable-slash-command: true\n---\n";
    let parsed = parse_skill_frontmatter(raw);

    assert!(parsed.has_frontmatter);
    assert_eq!(parsed.name.as_deref(), Some("it's-a-skill"));
    assert_eq!(parsed.description.as_deref(), Some("Line one.\nLine two."));
    assert_eq!(parsed.invocation_mode, SkillInvocationMode::ModelOnly);
}

#[test]
fn maps_user_invocable_false_and_defaults_to_auto() {
    let model_only = "---\nname: hidden\nuser-invocable: false\n---\nBody\n";
    assert_eq!(
        parse_skill_frontmatter(model_only).invocation_mode,
        SkillInvocationMode::ModelOnly
    );

    let auto = "---\nname: default-skill\ndescription: normal description\n---\n";
    assert_eq!(
        parse_skill_frontmatter(auto).invocation_mode,
        SkillInvocationMode::Auto
    );
}

#[test]
fn malformed_or_missing_frontmatter_falls_back_gracefully() {
    let unclosed = "---\nname: broken\ndescription: inside\nBody line here\n";
    let parsed = parse_skill_frontmatter(unclosed);
    assert!(!parsed.has_frontmatter);
    assert_eq!(parsed.invocation_mode, SkillInvocationMode::Auto);
    assert_eq!(parsed.name, None);
    assert_eq!(parsed.description.as_deref(), Some("inside"));

    let plain = "# Title\n\nHelpful plain body description.\n";
    let plain_parsed = parse_skill_frontmatter(plain);
    assert!(!plain_parsed.has_frontmatter);
    assert_eq!(
        plain_parsed.description.as_deref(),
        Some("Helpful plain body description.")
    );
}

#[test]
fn computes_budget_thresholds_and_subdirectories() {
    let root = std::env::temp_dir().join(format!("assetiweave-fm-meta-{}", Uuid::new_v4()));
    fs::create_dir_all(root.join("scripts")).unwrap();
    fs::create_dir_all(root.join("references")).unwrap();

    let exactly_800 = "line\n".repeat(800);
    let meta_800 = compute_skill_metadata(Some(&root), &exactly_800);
    assert_eq!(meta_800.entry_lines, 800);
    assert!(!meta_800.exceeds_line_budget);
    assert!(meta_800.has_scripts);
    assert!(meta_800.has_references);

    let lines_801 = "line\n".repeat(801);
    let meta_801 = compute_skill_metadata(Some(&root), &lines_801);
    assert_eq!(meta_801.entry_lines, 801);
    assert!(meta_801.exceeds_line_budget);

    let over_preload = "a".repeat(24 * 1024 + 1);
    let meta_preload = compute_skill_metadata(None, &over_preload);
    assert!(meta_preload.exceeds_preload_budget);
    assert!(!meta_preload.exceeds_byte_budget);
    assert!(!meta_preload.has_scripts);

    let over_byte = "a".repeat(45 * 1024 + 1);
    let meta_byte = compute_skill_metadata(None, &over_byte);
    assert!(meta_byte.exceeds_preload_budget);
    assert!(meta_byte.exceeds_byte_budget);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn normalizes_skill_slugs_cleanly() {
    assert_eq!(normalize_skill_slug("  my skill / name  "), "my-skill-name");
    assert_eq!(normalize_skill_slug("code_review-v2.1"), "code_review-v2.1");
    assert_eq!(normalize_skill_slug("中文 Skill"), "中文-Skill");
}
