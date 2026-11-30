use chrono::Utc;

use super::*;

fn limits(primary: Option<f64>, secondary: Option<f64>) -> CodexRateLimits {
    CodexRateLimits {
        limit_id: Some("codex".to_string()),
        plan_type: Some("plus".to_string()),
        rate_limit_reached_type: None,
        primary: primary.map(|percent| CodexRateLimitWindow {
            used_percent: percent,
            resets_at: Some(1_800_000_000),
            window_duration_mins: Some(300),
        }),
        secondary: secondary.map(|percent| CodexRateLimitWindow {
            used_percent: percent,
            resets_at: Some(1_800_500_000),
            window_duration_mins: Some(10_080),
        }),
        individual_limit: None,
    }
}

#[test]
fn maps_session_and_weekly_windows() {
    let snapshot = codex_usage_limits(&limits(Some(12.5), Some(64.0)), Utc::now());
    assert_eq!(snapshot.windows.len(), 2);
    assert_eq!(snapshot.windows[0].kind, UsageWindowKind::Session);
    assert_eq!(snapshot.windows[0].used_percent, 12.5);
    assert_eq!(snapshot.windows[0].window_duration_mins, Some(300));
    assert_eq!(snapshot.windows[1].kind, UsageWindowKind::Weekly);
    assert_eq!(snapshot.windows[1].used_percent, 64.0);
    assert!(snapshot.windows[0].resets_at.is_some());
    assert_eq!(snapshot.zero_spend_cap, Some(false));
}

#[test]
fn no_weekly_window_contributes_zero_to_pooled_view() {
    let snapshot = limits(Some(40.0), None);
    assert_eq!(pooled_weekly_used_percent(&snapshot), 0.0);
    assert_eq!(
        codex_usage_limits(&snapshot, Utc::now()).zero_spend_cap,
        Some(true)
    );
    assert_eq!(
        pooled_weekly_used_percent(&limits(Some(0.0), Some(77.0))),
        77.0
    );
}

#[test]
fn free_plan_primary_window_is_monthly() {
    let mut snapshot = limits(Some(10.0), None);
    snapshot.plan_type = Some("free".to_string());
    snapshot.primary = Some(CodexRateLimitWindow {
        used_percent: 10.0,
        resets_at: None,
        window_duration_mins: None,
    });
    let usage = codex_usage_limits(&snapshot, Utc::now());
    assert_eq!(usage.windows[0].kind, UsageWindowKind::Monthly);
    assert_eq!(usage.windows[0].window_duration_mins, Some(43_200));
}

#[test]
fn turn_usage_accumulates_thread_totals_as_deltas() {
    let mut accumulator = CodexTurnUsageAccumulator::default();
    let first = CodexTokenUsage {
        total: CodexTokenUsageBreakdown {
            input_tokens: 100,
            cached_input_tokens: 20,
            output_tokens: 10,
            reasoning_output_tokens: 5,
            ..Default::default()
        },
        last: CodexTokenUsageBreakdown {
            input_tokens: 100,
            output_tokens: 10,
            ..Default::default()
        },
    };
    let baseline = accumulator.observe(&first);
    assert_eq!(baseline.input_tokens, 0);

    let second = CodexTokenUsage {
        total: CodexTokenUsageBreakdown {
            input_tokens: 180,
            cached_input_tokens: 30,
            output_tokens: 42,
            reasoning_output_tokens: 9,
            ..Default::default()
        },
        last: CodexTokenUsageBreakdown::default(),
    };
    let delta = accumulator.observe(&second);
    assert_eq!(delta.input_tokens, 80);
    assert_eq!(delta.cached_input_tokens, 10);
    assert_eq!(delta.output_tokens, 32);
    assert_eq!(delta.reasoning_tokens, 4);

    let backwards = CodexTokenUsage {
        total: CodexTokenUsageBreakdown {
            input_tokens: 5,
            output_tokens: 2,
            ..Default::default()
        },
        last: CodexTokenUsageBreakdown {
            input_tokens: 5,
            output_tokens: 2,
            ..Default::default()
        },
    };
    let fallback = accumulator.observe(&backwards);
    assert_eq!(fallback.input_tokens, 5);
    assert_eq!(fallback.output_tokens, 2);
}

#[test]
fn classifies_rate_limit_errors_structurally() {
    let error = classify_codex_turn_error(
        Some("You have hit your usage limit. Try again in 2h."),
        Some("usageLimitExceeded"),
        None,
    )
    .expect("usage limit");
    assert!(error.is_usage_limit());
    assert_eq!(error.error_code(), "usageLimitExceeded");

    assert!(classify_codex_turn_error(Some("connection reset"), None, None).is_none());
}
