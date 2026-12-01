//! 终端构建件（kit）单测：表格样式开关、短哈希、折叠列表、字节格式化与 Hint 脚注。

use super::*;
use crate::args::OutputFormat;
use crate::render::core::OutputContext;
use comfy_table::Cell;

fn ctx(color: bool) -> OutputContext {
    OutputContext::new(OutputFormat::Table, color, color)
}

fn simple_table(color: bool) -> Table {
    let mut table = table(&ctx(color));
    header(&mut table, &["Name"]);
    table.add_row(vec![status_cell("ready", Tone::Ok)]);
    table
}

#[test]
fn short_hash_truncates_to_twelve_chars() {
    assert_eq!(
        short_hash("0123456789abcdef0123456789abcdef"),
        "0123456789ab"
    );
}

#[test]
fn short_hash_keeps_shorter_values_intact() {
    assert_eq!(short_hash("abc123"), "abc123");
    assert_eq!(short_hash(""), "");
}

#[test]
fn short_hash_never_splits_multibyte_chars() {
    let value = "一二三四五六七八九十十一十二十三";
    assert_eq!(short_hash(value), "一二三四五六七八九十十一");
}

#[test]
fn folded_list_reports_count_and_items() {
    let items = vec!["alpha".to_string(), "beta".to_string()];
    assert_eq!(
        folded_list("Unchanged", &items),
        "Unchanged (2): alpha, beta"
    );
}

#[test]
fn folded_list_is_empty_for_no_items() {
    assert_eq!(folded_list("Unchanged", &[]), "");
}

#[test]
fn human_bytes_formats_binary_units() {
    assert_eq!(human_bytes(0), "0 B");
    assert_eq!(human_bytes(512), "512 B");
    assert_eq!(human_bytes(1024), "1.0 KB");
    assert_eq!(human_bytes(1536), "1.5 KB");
    assert_eq!(human_bytes(1024 * 1024), "1.0 MB");
    assert_eq!(human_bytes(3 * 1024 * 1024 * 1024), "3.0 GB");
}

#[test]
fn hint_line_keeps_executable_hints_verbatim() {
    assert_eq!(hint_line("run 'aiwc version'"), "Hint: run 'aiwc version'");
}

#[test]
fn hint_line_wraps_freeform_hints_as_commands() {
    assert_eq!(hint_line("aiwc version"), "Hint: run 'aiwc version'");
}

#[test]
fn table_styles_headers_and_badges_when_color_enabled() {
    let rendered = simple_table(true).to_string();
    assert!(
        rendered.contains('\u{1b}'),
        "colour-enabled table must emit ANSI: {rendered}"
    );
}

#[test]
fn table_strips_styling_when_color_disabled() {
    let rendered = simple_table(false).to_string();
    assert!(
        !rendered.contains('\u{1b}'),
        "NO_COLOR table must be plain text: {rendered}"
    );
    assert!(rendered.contains("Name"));
    assert!(rendered.contains("ready"));
}

#[test]
fn status_cell_carries_tone_text() {
    let cell = status_cell("failed", Tone::Error);
    assert_eq!(cell.content(), "failed");
    let neutral = status_cell(String::from("skip"), Tone::Neutral);
    assert_eq!(neutral.content(), "skip");
}

#[test]
fn header_helper_accepts_multiple_columns() {
    let mut table = table(&ctx(false));
    header(&mut table, &["A", "B", "C"]);
    table.add_row(vec![Cell::new("1"), Cell::new("2"), Cell::new("3")]);
    let rendered = table.to_string();
    assert!(rendered.contains('A') && rendered.contains('B') && rendered.contains('C'));
}
