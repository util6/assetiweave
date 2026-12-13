//! Claude usage-limit windows, turn token usage and limit classification.

use std::collections::BTreeSet;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

use agent_contracts::{
    ProviderError, TurnUsage, TurnUsageStatus, UsageLimitWindow, UsageLimitsSnapshot,
    UsageWindowKind,
};

const SESSION_MINS: u32 = 5 * 60;
const WEEK_MINS: u32 = 7 * 24 * 60;
const MONTH_MINS: u32 = 30 * 24 * 60;

fn reset_at(value: Option<&Value>) -> Option<DateTime<Utc>> {
    let value = value?;
    if let Some(seconds) = value.as_i64() {
        return seconds
            .gt(&0)
            .then(|| Utc.timestamp_opt(seconds, 0).single())?;
    }
    let text = value.as_str()?.trim();
    if text.is_empty() {
        return None;
    }
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

fn utilization(window: &Value) -> Option<f64> {
    window
        .get("utilization")
        .or_else(|| window.get("used_percent"))
        .or_else(|| window.get("usedPercent"))
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 100.0))
}

fn window_from(
    id: &str,
    label: &str,
    kind: UsageWindowKind,
    duration: u32,
    value: &Value,
) -> Option<UsageLimitWindow> {
    Some(UsageLimitWindow {
        id: id.to_string(),
        kind,
        label: label.to_string(),
        model_ids: Vec::new(),
        used_percent: utilization(value)?,
        resets_at: reset_at(value.get("resets_at").or_else(|| value.get("resetsAt"))),
        window_duration_mins: Some(duration),
    })
}

fn rate_limits_object(response: &Value) -> Option<&Value> {
    response
        .get("rate_limits")
        .or_else(|| response.get("rateLimits"))
        .filter(|value| value.is_object())
}

/// Parses a `get_usage` control response into the shared snapshot.
pub fn usage_snapshot_from_control(
    response: &Value,
    checked_at: DateTime<Utc>,
) -> Option<UsageLimitsSnapshot> {
    let rate_limits = rate_limits_object(response)?;
    let mut windows = Vec::new();
    if let Some(window) = rate_limits
        .get("five_hour")
        .filter(|value| value.is_object())
    {
        if let Some(window) = window_from(
            "five_hour",
            "Session",
            UsageWindowKind::Session,
            SESSION_MINS,
            window,
        ) {
            windows.push(window);
        }
    }
    if let Some(window) = rate_limits
        .get("seven_day")
        .filter(|value| value.is_object())
    {
        if let Some(window) = window_from(
            "seven_day",
            "Weekly",
            UsageWindowKind::Weekly,
            WEEK_MINS,
            window,
        ) {
            windows.push(window);
        }
    }
    if let Some(scoped) = rate_limits.get("model_scoped").and_then(Value::as_array) {
        for entry in scoped {
            let Some(name) = entry.get("display_name").and_then(Value::as_str) else {
                continue;
            };
            let id = format!(
                "seven_day_{}",
                name.to_ascii_lowercase()
                    .chars()
                    .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
                    .collect::<String>()
            );
            if let Some(mut window) = window_from(
                &id,
                &format!("Weekly · {name}"),
                UsageWindowKind::Weekly,
                WEEK_MINS,
                entry,
            ) {
                window.model_ids.push(name.to_string());
                windows.push(window);
            }
        }
    }
    let zero_spend_cap = rate_limits
        .get("extra_usage")
        .and_then(|extra| extra.get("is_enabled"))
        .and_then(Value::as_bool)
        .map(|enabled| !enabled);
    let available = response
        .get("rate_limits_available")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let plan_label = response
        .get("plan")
        .or_else(|| response.get("subscription_type"))
        .or_else(|| response.get("subscriptionType"))
        .or_else(|| response.get("plan_type"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Some(UsageLimitsSnapshot {
        checked_at,
        windows,
        zero_spend_cap,
        unavailable_reason: (!available)
            .then_some(agent_contracts::UsageUnavailableReason::Unsupported),
        unavailable_message: None,
        plan_label,
    })
}

/// Builds a snapshot from one streamed `rate_limit_event` payload.
pub fn usage_snapshot_from_rate_limit(
    info: &Value,
    checked_at: DateTime<Utc>,
) -> Option<UsageLimitsSnapshot> {
    let status = info
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if status != "rejected" && status != "allowed" {
        return None;
    }
    let rate_type = info
        .get("rateLimitType")
        .or_else(|| info.get("rate_limit_type"))
        .and_then(Value::as_str)
        .unwrap_or("five_hour");
    let (id, label, kind, duration) = match rate_type {
        "seven_day" | "weekly" => ("seven_day", "Weekly", UsageWindowKind::Weekly, WEEK_MINS),
        "seven_day_opus" => (
            "seven_day_opus",
            "Weekly · Opus",
            UsageWindowKind::Weekly,
            WEEK_MINS,
        ),
        "seven_day_sonnet" => (
            "seven_day_sonnet",
            "Weekly · Sonnet",
            UsageWindowKind::Weekly,
            WEEK_MINS,
        ),
        "monthly" => ("monthly", "Monthly", UsageWindowKind::Monthly, MONTH_MINS),
        _ => (
            "five_hour",
            "Session",
            UsageWindowKind::Session,
            SESSION_MINS,
        ),
    };
    let mut window = UsageLimitWindow {
        id: id.to_string(),
        kind,
        label: label.to_string(),
        model_ids: Vec::new(),
        used_percent: if status == "rejected" { 100.0 } else { 0.0 },
        resets_at: reset_at(info.get("resetsAt").or_else(|| info.get("resets_at"))),
        window_duration_mins: Some(duration),
    };
    if id.starts_with("seven_day_") && id != "seven_day" {
        window
            .model_ids
            .push(id.trim_start_matches("seven_day_").to_string());
    }
    Some(UsageLimitsSnapshot {
        checked_at,
        windows: vec![window],
        zero_spend_cap: None,
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: None,
    })
}

/// Classifies a rejected rate-limit event or HTTP 429 result as [`ProviderError::UsageLimit`].
pub fn classify_claude_usage_limit(
    info: Option<&Value>,
    api_error_status: Option<i64>,
    message: Option<&str>,
) -> Option<ProviderError> {
    let rejected = info
        .and_then(|info| info.get("status"))
        .and_then(Value::as_str)
        == Some("rejected");
    let limited = rejected || api_error_status == Some(429);
    if !limited {
        return None;
    }
    let resets_at =
        info.and_then(|info| reset_at(info.get("resetsAt").or_else(|| info.get("resets_at"))));
    let rate_type = info
        .and_then(|info| {
            info.get("rateLimitType")
                .or_else(|| info.get("rate_limit_type"))
        })
        .and_then(Value::as_str)
        .unwrap_or("usage");
    Some(ProviderError::UsageLimit {
        resets_at,
        message: message
            .map(str::to_string)
            .unwrap_or_else(|| format!("Claude {rate_type} limit reached.")),
        code: Some("claude_usage_limit".to_string()),
        verification_url: None,
    })
}

fn counter(usage: &Value, key: &str) -> u64 {
    usage.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Maps a Claude Code `result` frame's usage into the canonical five counters.
pub fn turn_usage_from_result(result: &Value) -> TurnUsage {
    let usage = result.get("usage").cloned().unwrap_or(Value::Null);
    let models = result
        .get("modelUsage")
        .or_else(|| result.get("model_usage"))
        .and_then(Value::as_object)
        .map(|models| models.keys().cloned().collect::<BTreeSet<_>>())
        .map(|models| models.into_iter().collect::<Vec<_>>())
        .unwrap_or_default();
    let has_usage = result.get("usage").is_some();
    TurnUsage {
        input_tokens: counter(&usage, "input_tokens"),
        cached_input_tokens: counter(&usage, "cache_read_input_tokens"),
        cache_creation_tokens: counter(&usage, "cache_creation_input_tokens"),
        reasoning_tokens: usage
            .get("output_tokens_details")
            .and_then(|details| details.get("thinking_tokens"))
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: counter(&usage, "output_tokens"),
        cost_usd: result.get("total_cost_usd").and_then(Value::as_f64),
        currency: result
            .get("total_cost_usd")
            .and_then(Value::as_f64)
            .map(|_| "USD".to_string()),
        usage_status: if has_usage {
            TurnUsageStatus::Complete
        } else {
            TurnUsageStatus::Unavailable
        },
        has_subagents: !models.is_empty(),
        models,
    }
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
