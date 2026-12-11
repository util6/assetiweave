use super::*;

#[test]
fn collapses_every_kind_of_whitespace_into_one_space() {
    assert_eq!(
        single_line_truncated("a\nb\r\n\tc  d", 100, "…"),
        "a b c d",
        "换行、回车、制表与连续空格都必须折叠成一个空格"
    );
}

#[test]
fn leaves_short_text_untouched_and_untruncated() {
    assert_eq!(
        single_line_truncated("  hello  world ", 100, "…"),
        "hello world"
    );
    assert_eq!(
        single_line_truncated("exactly-ten", 11, "…"),
        "exactly-ten",
        "字符数等于上限时不应截断"
    );
}

#[test]
fn truncation_budget_includes_the_ellipsis_and_counts_characters() {
    // 中文按字符数而非字节数计：20 个汉字 + "…" 刚好超出 10。
    let text = "会话前置同步超时告警摘要";
    let truncated = single_line_truncated(text, 10, "…");
    assert_eq!(truncated.chars().count(), 10);
    assert!(truncated.ends_with('…'));
    assert!(text.starts_with(truncated.trim_end_matches('…')));

    let dotted = single_line_truncated("abcdefghijklmn", 10, "...");
    assert_eq!(dotted, "abcdefg...");
    assert_eq!(dotted.chars().count(), 10);
}

#[test]
fn ellipsis_longer_than_budget_degrades_to_no_content() {
    assert_eq!(single_line_truncated("abcdefghijklmn", 2, "..."), "...");
}
