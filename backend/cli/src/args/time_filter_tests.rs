use chrono::{Duration, TimeZone, Utc};

use super::{parse_time_window, TimeFilterArgs, TimeUnit};

fn fixed_now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 12, 0, 0).unwrap()
}

fn expect_error(raw: &str) -> crate::error::CliError {
    *parse_time_window(raw).expect_err(&format!("'{raw}' must be rejected"))
}

#[test]
fn parses_hours_suffix() {
    let window = parse_time_window("24h").expect("24h is valid");
    assert_eq!(window.amount, 24);
    assert_eq!(window.unit, TimeUnit::Hours);
    assert_eq!(window.hours(), 24);
    assert_eq!(window.describe(), "in past 24 hours");
}

#[test]
fn parses_days_suffix_into_hours() {
    let window = parse_time_window("7d").expect("7d is valid");
    assert_eq!(window.amount, 7);
    assert_eq!(window.unit, TimeUnit::Days);
    assert_eq!(window.hours(), 168);
    assert_eq!(window.describe(), "in past 7 days");
}

#[test]
fn unit_suffix_is_case_insensitive() {
    assert_eq!(parse_time_window("48H").unwrap().hours(), 48);
    assert_eq!(parse_time_window("30D").unwrap().hours(), 720);
}

#[test]
fn surrounding_whitespace_is_ignored() {
    assert_eq!(parse_time_window("  24h ").unwrap().hours(), 24);
}

#[test]
fn since_is_now_minus_window() {
    let window = parse_time_window("48h").unwrap();
    assert_eq!(window.since(fixed_now()), fixed_now() - Duration::hours(48));

    let days = parse_time_window("2d").unwrap();
    assert_eq!(days.since(fixed_now()), fixed_now() - Duration::hours(48));
}

#[test]
fn rejects_zero_duration() {
    let err = expect_error("0h");
    assert_eq!(err.code, "INVALID_PARAMETER");
    assert!(err.message.contains("0h"), "message: {}", err.message);
    let hint = err.hint.expect("hint present");
    assert!(hint.contains("<N>h"), "hint: {hint}");
    assert!(hint.contains("<N>d"), "hint: {hint}");
}

#[test]
fn rejects_zero_days() {
    let err = expect_error("0d");
    assert_eq!(err.code, "INVALID_PARAMETER");
}

#[test]
fn rejects_negative_duration() {
    let err = expect_error("-1d");
    assert_eq!(err.code, "INVALID_PARAMETER");
    assert!(err.message.contains("-1d"), "message: {}", err.message);
}

#[test]
fn rejects_bare_integer_without_unit() {
    let err = expect_error("24");
    assert_eq!(err.code, "INVALID_PARAMETER");
    assert!(err.message.contains("24"), "message: {}", err.message);
}

#[test]
fn rejects_absolute_date() {
    let err = expect_error("2026-10-13");
    assert_eq!(err.code, "INVALID_PARAMETER");
}

#[test]
fn rejects_natural_language_words() {
    for raw in ["yesterday", "today", "now"] {
        let err = expect_error(raw);
        assert_eq!(err.code, "INVALID_PARAMETER", "raw: {raw}");
    }
}

#[test]
fn rejects_range_expressions() {
    for raw in ["2026-10-13..2026-10-20", "1h..2h", "1h - 2h"] {
        let err = expect_error(raw);
        assert_eq!(err.code, "INVALID_PARAMETER", "raw: {raw}");
    }
}

#[test]
fn rejects_fractional_duration() {
    for raw in ["1.5h", "0.5d"] {
        let err = expect_error(raw);
        assert_eq!(err.code, "INVALID_PARAMETER", "raw: {raw}");
    }
}

#[test]
fn rejects_missing_amount() {
    for raw in ["h", "d"] {
        let err = expect_error(raw);
        assert_eq!(err.code, "INVALID_PARAMETER", "raw: {raw}");
    }
}

#[test]
fn rejects_empty_input() {
    for raw in ["", "   "] {
        let err = expect_error(raw);
        assert_eq!(err.code, "INVALID_PARAMETER", "raw: {raw:?}");
    }
}

#[test]
fn rejects_overflowing_duration() {
    let err = expect_error("999999999999999999999999h");
    assert_eq!(err.code, "INVALID_PARAMETER");
    assert!(
        err.message.to_lowercase().contains("too large"),
        "message: {}",
        err.message
    );
}

#[test]
fn rejects_days_that_overflow_hours() {
    // `u64::MAX` 天换算成小时会溢出 i64，必须被明确拒绝而不是静默回绕。
    let err = expect_error("18446744073709551615d");
    assert_eq!(err.code, "INVALID_PARAMETER");
}

#[test]
fn resolve_returns_none_when_absent() {
    let args = TimeFilterArgs { time: None };
    assert!(args.resolve().expect("no time is fine").is_none());
}

#[test]
fn resolve_returns_window_when_present() {
    let args = TimeFilterArgs {
        time: Some("30d".to_string()),
    };
    let window = args.resolve().expect("30d is valid").expect("window");
    assert_eq!(window.hours(), 720);
}

#[test]
fn resolve_forwards_validation_error() {
    let args = TimeFilterArgs {
        time: Some("yesterday".to_string()),
    };
    let err = args.resolve().expect_err("natural words are rejected");
    assert_eq!(err.code, "INVALID_PARAMETER");
}
