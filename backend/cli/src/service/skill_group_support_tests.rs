//! `--members-stdin` 纯解析与稳定去重单元测试（#468）。

use super::*;

#[test]
fn parse_stdin_empty_and_whitespace_is_empty() {
    assert!(parse_members_stdin_text("").expect("empty").is_empty());
    assert!(parse_members_stdin_text("  \n\t\r\n")
        .expect("ws")
        .is_empty());
}

#[test]
fn parse_stdin_lines_trims_drops_empty_and_dedupes_stably() {
    let parsed =
        parse_members_stdin_text("  beta-skill \r\n\n alpha-skill\nbeta-skill\n  \nalpha-skill\n")
            .expect("lines");
    assert_eq!(parsed, vec!["beta-skill", "alpha-skill"]);
}

#[test]
fn parse_stdin_json_array_trims_and_dedupes_stably() {
    let parsed =
        parse_members_stdin_text(r#"[" beta-skill ", "alpha-skill", "beta-skill", "", "  "] "#)
            .expect("json array");
    assert_eq!(parsed, vec!["beta-skill", "alpha-skill"]);
}

#[test]
fn parse_stdin_rejects_invalid_or_non_string_json() {
    let malformed = parse_members_stdin_text(r#"["alpha-skill","#).expect_err("malformed json");
    assert_eq!(malformed.code, "INVALID_PARAMETER");
    assert!(malformed.message.contains("--members-stdin"));
    assert!(malformed.hint.is_some());

    let non_string = parse_members_stdin_text(r#"["alpha-skill", 42]"#).expect_err("non-string");
    assert_eq!(non_string.code, "INVALID_PARAMETER");
    assert!(non_string.message.contains("--members-stdin"));
}

#[test]
fn dedupe_trimmed_preserves_first_seen_order() {
    let deduped = dedupe_trimmed(vec![
        " b ".to_string(),
        "a".to_string(),
        "b".to_string(),
        "".to_string(),
        "a".to_string(),
        "c".to_string(),
    ]);
    assert_eq!(deduped, vec!["b", "a", "c"]);
}

#[test]
fn resolve_rules_rejects_empty_source_reference() {
    let input = SkillGroupRulesInput {
        source_refs: vec!["  ".to_string()],
        globs: vec![],
        name_contains: None,
    };
    let err = resolve_rules(&input, &[]).expect_err("empty source ref must fail");
    assert_eq!(err.code, "INVALID_PARAMETER");
    assert!(err.message.contains("cannot be empty"));
}
