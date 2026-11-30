//! Classification of Antigravity turn failures, with structured quota errors.
//!
//! Antigravity reports upstream Google API failures as an end-turn chat message and a session
//! error step. The control plane needs quota exhaustion as [`ProviderError::UsageLimit`] with a
//! reset timestamp so countdowns and auto-failover pools can react.

use chrono::{DateTime, TimeZone, Utc};
use regex::Regex;
use std::sync::OnceLock;

use agent_contracts::{ProviderError, TurnTerminalStatus};

const QUOTA_MESSAGE: &str = "You have reached your Antigravity quota for this period.";
const RESET_TIMESTAMP_PATTERN: &str = r"\bquotaResetTimeStamp:([^\s\]]+)";
const GO_DURATION_PATTERN: &str = r"([0-9]+(?:\.[0-9]+)?)(ns|us|µs|μs|ms|h|m|s)";

fn timestamp_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(RESET_TIMESTAMP_PATTERN).expect("reset timestamp pattern"))
}

fn reset_delay_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"\b(?:quotaResetDelay|retryDelay):([0-9a-zµμ.]+)").expect("reset delay")
    })
}

fn resets_in_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\bResets in ([0-9a-zµμ.]+)").expect("resets in"))
}

fn go_duration_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(GO_DURATION_PATTERN).expect("duration pattern"))
}

fn api_error_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"Error ([0-9]{3}), Message: (.*?), Status: ([A-Z_]+|[0-9]{3}[^,\n]*)")
            .expect("api error pattern")
    })
}

fn status_error_regex() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"([A-Z_]+) \(code ([0-9]{3})\): (.*)").expect("status error pattern")
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ApiError {
    http_status: String,
    message: String,
    status: String,
}

fn parse_api_error(text: &str) -> Option<ApiError> {
    if let Some(captures) = api_error_regex().captures(text) {
        return Some(ApiError {
            http_status: captures.get(1)?.as_str().to_string(),
            message: captures.get(2)?.as_str().trim().to_string(),
            status: captures.get(3)?.as_str().to_string(),
        });
    }
    let captures = status_error_regex().captures(text)?;
    Some(ApiError {
        http_status: captures.get(2)?.as_str().to_string(),
        message: captures.get(3)?.as_str().trim().to_string(),
        status: captures.get(1)?.as_str().to_string(),
    })
}

fn parse_go_duration(raw: &str) -> Option<i64> {
    let mut total_ms = 0.0_f64;
    let mut matched = false;
    for captures in go_duration_regex().captures_iter(raw) {
        matched = true;
        let amount: f64 = captures.get(1)?.as_str().parse().ok()?;
        let unit = captures.get(2)?.as_str();
        let factor_ms = match unit {
            "ns" => 1e-6,
            "us" | "µs" | "μs" => 1e-3,
            "ms" => 1.0,
            "s" => 1_000.0,
            "m" => 60_000.0,
            "h" => 3_600_000.0,
            _ => return None,
        };
        total_ms += amount * factor_ms;
    }
    (matched && total_ms > 0.0).then_some(total_ms.round() as i64)
}

/// Returns the quota reset timestamp encoded in an Antigravity error text.
pub fn reset_timestamp(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if let Some(captures) = timestamp_regex().captures(text) {
        if let Some(parsed) = captures
            .get(1)
            .and_then(|value| DateTime::parse_from_rfc3339(value.as_str()).ok())
        {
            return Some(parsed.with_timezone(&Utc));
        }
    }
    let delay = reset_delay_regex()
        .captures(text)
        .and_then(|captures| captures.get(1))
        .and_then(|value| parse_go_duration(value.as_str()))
        .or_else(|| {
            resets_in_regex()
                .captures(text)
                .and_then(|captures| captures.get(1))
                .and_then(|value| parse_go_duration(value.as_str()))
        })?;
    Utc.timestamp_millis_opt(now.timestamp_millis() + delay)
        .single()
}

fn is_rate_limited(api: &ApiError) -> bool {
    api.http_status == "429" || api.status == "RESOURCE_EXHAUSTED"
}

/// Classifies a non-empty Antigravity failure text.
///
/// Returns `None` when the text does not describe a recognizable failure.
pub fn classify_failure(text: &str, now: DateTime<Utc>) -> Option<ProviderError> {
    if text.trim().is_empty() {
        return None;
    }
    let api = parse_api_error(text);
    if text.contains("QUOTA_EXHAUSTED") {
        return Some(ProviderError::UsageLimit {
            resets_at: reset_timestamp(text, now),
            message: QUOTA_MESSAGE.to_string(),
            code: api
                .as_ref()
                .map(|api| api.status.clone())
                .or_else(|| Some("QUOTA_EXHAUSTED".to_string())),
            verification_url: None,
        });
    }
    if api.as_ref().is_some_and(is_rate_limited) {
        let api = api.expect("rate-limited api error");
        return Some(ProviderError::UsageLimit {
            resets_at: reset_timestamp(text, now),
            message: if api.message.is_empty() {
                "Antigravity rate limit reached.".to_string()
            } else {
                api.message
            },
            code: Some(api.status),
            verification_url: None,
        });
    }
    if text.contains("INVALID_THINKING_SIGNATURE") {
        return Some(ProviderError::Other {
            message: "Antigravity's saved conversation can no longer be sent to the model. The next message starts a fresh Antigravity session with this thread's context."
                .to_string(),
            retryable: true,
        });
    }
    // Some quota responses carry only the human-readable countdown.
    if text.contains("Resets in") || text.contains("quotaResetDelay") {
        return Some(ProviderError::UsageLimit {
            resets_at: reset_timestamp(text, now),
            message: QUOTA_MESSAGE.to_string(),
            code: Some("QUOTA_EXHAUSTED".to_string()),
            verification_url: None,
        });
    }
    let api = api?;
    let status: i32 = api.http_status.parse().ok()?;
    Some(ProviderError::Other {
        message: if api.message.is_empty() {
            "Antigravity stopped this turn because of an error.".to_string()
        } else {
            api.message
        },
        retryable: status >= 500,
    })
}

/// Decides whether a finished prompt terminated normally or as a failure.
pub fn finish_status(
    stop_reason: &str,
    error_text: Option<&str>,
    now: DateTime<Utc>,
) -> (TurnTerminalStatus, Option<ProviderError>) {
    let reason = stop_reason.trim();
    if reason == "cancelled" || reason == "canceled" {
        return (TurnTerminalStatus::Cancelled, None);
    }
    if reason == "refusal" {
        let error = error_text
            .and_then(|text| classify_failure(text, now))
            .unwrap_or_else(|| ProviderError::UsageLimit {
                resets_at: error_text.and_then(|text| reset_timestamp(text, now)),
                message: QUOTA_MESSAGE.to_string(),
                code: Some("QUOTA_EXHAUSTED".to_string()),
                verification_url: None,
            });
        return (TurnTerminalStatus::Failed, Some(error));
    }
    if let Some(error) = error_text.and_then(|text| classify_failure(text, now)) {
        return (TurnTerminalStatus::Failed, Some(error));
    }
    match reason {
        "end_turn" | "endturn" => (TurnTerminalStatus::Completed, None),
        "max_tokens" | "max_turn_requests" | "maxtokens" | "maxturnrequests" => (
            TurnTerminalStatus::Failed,
            Some(ProviderError::Other {
                message: "Antigravity stopped this turn at its limit.".to_string(),
                retryable: true,
            }),
        ),
        "" => (TurnTerminalStatus::Completed, None),
        other => (
            TurnTerminalStatus::Failed,
            Some(ProviderError::Other {
                message: format!("Antigravity stopped this turn: {other}"),
                retryable: false,
            }),
        ),
    }
}

#[cfg(test)]
#[path = "usage_limit_tests.rs"]
mod tests;
