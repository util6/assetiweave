use super::*;

#[test]
fn truncate_preview_collapses_whitespace_and_caps_unicode_chars() {
    assert_eq!(
        truncate_preview("  用 $tdd\n\n修好 bug  "),
        "用 $tdd 修好 bug"
    );

    let long = "测".repeat(MAX_PROMPT_PREVIEW_CHARS + 10);
    let truncated = truncate_preview(&long);
    assert_eq!(truncated.chars().count(), MAX_PROMPT_PREVIEW_CHARS + 1);
    assert!(truncated.ends_with('…'));
}
