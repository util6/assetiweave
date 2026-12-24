//! HTTP status, `Retry-After`, and transport error mapping into [`ProviderError`].

use agent_contracts::ProviderError;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::header::RETRY_AFTER;
use reqwest::StatusCode;

/// Parses a `Retry-After` header (integer seconds or HTTP-date) into an expiry timestamp.
pub fn parse_retry_after(value: Option<&str>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let raw = value?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(seconds) = raw.parse::<i64>() {
        if seconds >= 0 {
            return Some(now + ChronoDuration::seconds(seconds));
        }
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(raw) {
        return Some(dt.with_timezone(&Utc));
    }
    None
}

/// Extracts a concise human-readable error message from an OpenAI-style JSON error body.
pub fn extract_error_message(status: StatusCode, body: &str) -> String {
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(msg) = json
            .get("error")
            .and_then(|err| err.get("message"))
            .and_then(|m| m.as_str())
            .filter(|m| !m.trim().is_empty())
        {
            return format!("HTTP {}: {}", status.as_u16(), msg.trim());
        }
        if let Some(msg) = json
            .get("message")
            .and_then(|m| m.as_str())
            .filter(|m| !m.trim().is_empty())
        {
            return format!("HTTP {}: {}", status.as_u16(), msg.trim());
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!(
            "HTTP {} {}",
            status.as_u16(),
            status.canonical_reason().unwrap_or("Error")
        )
    } else {
        let preview: String = trimmed.chars().take(240).collect();
        format!("HTTP {}: {preview}", status.as_u16())
    }
}

/// Maps a non-2xx HTTP response into a structured [`ProviderError`].
pub fn map_http_status_error(
    operation: &str,
    status: StatusCode,
    headers: &reqwest::header::HeaderMap,
    body: &str,
) -> ProviderError {
    let message = extract_error_message(status, body);
    match status {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => ProviderError::AuthRequired {
            message,
            requires_sign_in: true,
        },
        StatusCode::TOO_MANY_REQUESTS => {
            let retry_after = headers.get(RETRY_AFTER).and_then(|h| h.to_str().ok());
            let resets_at = parse_retry_after(retry_after, Utc::now());
            ProviderError::usage_limit(resets_at, message)
        }
        s if s.is_server_error() || s == StatusCode::REQUEST_TIMEOUT => ProviderError::Protocol {
            operation: operation.to_string(),
            message,
            retryable: true,
        },
        _ => ProviderError::Protocol {
            operation: operation.to_string(),
            message,
            retryable: false,
        },
    }
}

/// Maps a `reqwest::Error` transport failure into [`ProviderError`].
pub fn map_reqwest_error(operation: &str, error: reqwest::Error) -> ProviderError {
    if error.is_timeout() {
        ProviderError::Timeout {
            message: format!("{operation} timed out: {error}"),
        }
    } else {
        ProviderError::Protocol {
            operation: operation.to_string(),
            message: error.to_string(),
            retryable: error.is_connect() || error.is_request() || error.is_body(),
        }
    }
}
