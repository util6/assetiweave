use chrono::TimeZone as _;

use super::*;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 26, 12, 0, 0)
        .single()
        .expect("time")
}

#[test]
fn quota_exhaustion_becomes_a_structured_usage_limit() {
    let text = r#"Error 429, Message: You have exhausted your quota., Status: RESOURCE_EXHAUSTED [reason:QUOTA_EXHAUSTED quotaResetTimeStamp:2026-11-26T18:30:00Z quotaResetDelay:6h30m0s]"#;
    let error = classify_failure(text, now()).expect("classified");
    match error {
        ProviderError::UsageLimit {
            resets_at,
            code,
            message,
            ..
        } => {
            assert_eq!(message, QUOTA_MESSAGE);
            assert_eq!(code.as_deref(), Some("RESOURCE_EXHAUSTED"));
            assert_eq!(
                resets_at,
                Some(
                    Utc.with_ymd_and_hms(2026, 11, 26, 18, 30, 0)
                        .single()
                        .expect("timestamp")
                )
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn reset_delay_and_resets_in_are_anchored_to_the_turn_time() {
    let delay = classify_failure(
        "Error 429, Message: limited, Status: RESOURCE_EXHAUSTED [quotaResetDelay:4m42s]",
        now(),
    )
    .expect("delay");
    assert_eq!(
        delay.resets_at(),
        Some(now() + chrono::Duration::seconds(282))
    );

    let resets_in = classify_failure(
        "You have reached your Antigravity quota for this period. Resets in 1h2m3s.",
        now(),
    )
    .expect("resets in");
    assert_eq!(
        resets_in.resets_at(),
        Some(now() + chrono::Duration::seconds(3_723))
    );
}

#[test]
fn status_style_errors_are_recognized() {
    let rate_limited = classify_failure("RESOURCE_EXHAUSTED (code 429): Too many requests", now())
        .expect("status style");
    assert!(rate_limited.is_usage_limit());
    assert_eq!(rate_limited.error_code(), "RESOURCE_EXHAUSTED");

    let server =
        classify_failure("INTERNAL (code 500): backend exploded", now()).expect("server error");
    assert!(!server.is_usage_limit());
    assert!(server.is_retryable());

    let not_found =
        classify_failure("NOT_FOUND (code 404): unknown model", now()).expect("not found");
    assert!(!not_found.is_retryable());
}

#[test]
fn unknown_or_empty_text_is_not_classified() {
    assert_eq!(classify_failure("", now()), None);
    assert_eq!(classify_failure("all good", now()), None);
}

#[test]
fn refusal_always_terminates_as_a_usage_limit() {
    let (status, error) = finish_status("refusal", None, now());
    assert_eq!(status, TurnTerminalStatus::Failed);
    assert!(error.expect("error").is_usage_limit());
}

#[test]
fn prompt_outcomes_map_to_terminal_statuses() {
    assert_eq!(
        finish_status("end_turn", None, now()),
        (TurnTerminalStatus::Completed, None)
    );
    assert_eq!(
        finish_status("cancelled", None, now()).0,
        TurnTerminalStatus::Cancelled
    );
    assert_eq!(
        finish_status("max_tokens", None, now()).0,
        TurnTerminalStatus::Failed
    );
    let (status, error) = finish_status(
        "end_turn",
        Some("QUOTA_EXHAUSTED: quotaResetDelay:30s"),
        now(),
    );
    assert_eq!(status, TurnTerminalStatus::Failed);
    assert_eq!(
        error.expect("error").resets_at(),
        Some(now() + chrono::Duration::seconds(30))
    );
}

#[test]
fn malformed_timestamps_fall_back_to_delays() {
    let text = "quotaResetTimeStamp:not-a-time quotaResetDelay:90s";
    assert_eq!(
        reset_timestamp(text, now()),
        Some(now() + chrono::Duration::seconds(90))
    );
    assert_eq!(reset_timestamp("nothing here", now()), None);
}
