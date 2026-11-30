use agent_contracts::{TurnUsageStatus, UsageWindowKind};
use chrono::Utc;
use serde_json::json;

use super::*;

#[test]
fn control_usage_maps_session_and_weekly_windows() {
    let response = json!({
        "rate_limits_available": true,
        "rate_limits": {
            "five_hour": { "utilization": 32.0, "resets_at": "2026-11-26T12:00:00Z" },
            "seven_day": { "utilization": 61.5, "resets_at": "2026-12-01T00:00:00Z" },
            "model_scoped": [
                { "display_name": "Opus", "utilization": 80.0, "resets_at": null }
            ],
            "extra_usage": { "is_enabled": false }
        }
    });
    let snapshot = usage_snapshot_from_control(&response, Utc::now()).expect("usage");
    assert_eq!(snapshot.windows.len(), 3);
    assert_eq!(snapshot.windows[0].kind, UsageWindowKind::Session);
    assert_eq!(snapshot.windows[0].used_percent, 32.0);
    assert_eq!(snapshot.windows[1].kind, UsageWindowKind::Weekly);
    assert_eq!(snapshot.windows[2].label, "Weekly · Opus");
    assert_eq!(snapshot.windows[2].model_ids, vec!["Opus".to_string()]);
    assert_eq!(snapshot.zero_spend_cap, Some(true));
}

#[test]
fn rate_limit_event_produces_a_window_and_structured_error() {
    let info = json!({
        "status": "rejected",
        "rateLimitType": "five_hour",
        "resetsAt": 1_800_000_000,
    });
    let snapshot = usage_snapshot_from_rate_limit(&info, Utc::now()).expect("snapshot");
    assert_eq!(snapshot.windows.len(), 1);
    assert_eq!(snapshot.windows[0].kind, UsageWindowKind::Session);
    assert_eq!(snapshot.windows[0].used_percent, 100.0);
    assert!(snapshot.windows[0].resets_at.is_some());

    let error = classify_claude_usage_limit(Some(&info), None, None).expect("limit");
    assert!(error.is_usage_limit());
    assert!(error.resets_at().is_some());
}

#[test]
fn http_429_without_rate_info_is_a_usage_limit() {
    let error =
        classify_claude_usage_limit(None, Some(429), Some("Claude API rate limit reached."))
            .expect("limit");
    assert!(error.is_usage_limit());
}

#[test]
fn result_usage_maps_canonical_five_counters() {
    let result = json!({
        "usage": {
            "input_tokens": 12,
            "cache_read_input_tokens": 34,
            "cache_creation_input_tokens": 56,
            "output_tokens": 78,
            "output_tokens_details": { "thinking_tokens": 9 },
        },
        "total_cost_usd": 0.25,
        "modelUsage": { "claude-opus-5-5": {} },
    });
    let usage = turn_usage_from_result(&result);
    assert_eq!(usage.input_tokens, 12);
    assert_eq!(usage.cached_input_tokens, 34);
    assert_eq!(usage.cache_creation_tokens, 56);
    assert_eq!(usage.output_tokens, 78);
    assert_eq!(usage.reasoning_tokens, 9);
    assert_eq!(usage.cost_usd, Some(0.25));
    assert_eq!(usage.usage_status, TurnUsageStatus::Complete);
    assert!(usage.has_subagents);
    assert_eq!(usage.models, vec!["claude-opus-5-5".to_string()]);
}
