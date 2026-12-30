//! Cross-provider failure classification.
//!
//! Drivers receive failures as opaque stderr text or subprocess exits. The orchestration layer
//! needs a stable taxonomy — most importantly a structured [`ProviderError::UsageLimit`] carrying
//! `resets_at` so failover pools can schedule a retry.

use agent_contracts::ProviderError;
use chrono::{DateTime, Utc};

const USAGE_LIMIT_PATTERNS: &[&str] = &[
    "usage limit",
    "rate limit",
    "rate-limit",
    "quota",
    "too many requests",
    "429",
    "insufficient_quota",
    "exceeded your current quota",
];

const AUTH_PATTERNS: &[&str] = &[
    "unauthorized",
    "401",
    "invalid api key",
    "invalid_api_key",
    "authentication",
    "please log in",
    "login required",
    "not logged in",
    "sign in",
];

const MISSING_PATTERNS: &[&str] = &[
    "no such file",
    "not found",
    "enoent",
    "executable",
    "command not found",
];

const TIMEOUT_PATTERNS: &[&str] = &["timed out", "timeout", "deadline exceeded"];

/// Classifies provider stderr/error text into the shared error taxonomy.
pub fn classify_failure(message: impl AsRef<str>) -> ProviderError {
    let text = message.as_ref();
    let normalized = text.trim();
    if normalized.is_empty() {
        return ProviderError::Other {
            message: "provider reported an empty failure".to_string(),
            retryable: false,
        };
    }
    let lowered = normalized.to_ascii_lowercase();
    if contains_any(&lowered, USAGE_LIMIT_PATTERNS) {
        return ProviderError::UsageLimit {
            resets_at: extract_reset_at(normalized),
            message: truncate(normalized),
            code: Some("usage_limit".to_string()),
            verification_url: None,
        };
    }
    if contains_any(&lowered, AUTH_PATTERNS) {
        return ProviderError::AuthRequired {
            message: truncate(normalized),
            requires_sign_in: true,
        };
    }
    if contains_any(&lowered, MISSING_PATTERNS) {
        return ProviderError::RuntimeUnavailable {
            message: truncate(normalized),
        };
    }
    if contains_any(&lowered, TIMEOUT_PATTERNS) {
        return ProviderError::Timeout {
            message: truncate(normalized),
        };
    }
    ProviderError::Protocol {
        operation: "provider".to_string(),
        message: truncate(normalized),
        retryable: true,
    }
}

/// Classifies an unexpected child-process exit, preserving stderr context.
pub fn classify_process_exit(
    code: Option<i32>,
    signal: Option<&str>,
    stderr: &str,
) -> ProviderError {
    let classified = classify_failure(stderr);
    if matches!(classified, ProviderError::Protocol { .. }) || stderr.trim().is_empty() {
        return ProviderError::ProcessExited {
            code,
            signal: signal.map(str::to_owned),
            message: if stderr.trim().is_empty() {
                format!("provider process exited with code {code:?}")
            } else {
                truncate(stderr.trim())
            },
            retryable: code != Some(0),
        };
    }
    classified
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

fn truncate(text: &str) -> String {
    text.chars().take(1000).collect()
}

fn extract_reset_at(text: &str) -> Option<DateTime<Utc>> {
    text.split(|character: char| {
        character.is_whitespace() || matches!(character, ',' | ';' | '(' | ')' | '"' | '\'')
    })
    .map(|token| {
        token.trim_matches(|c: char| {
            !c.is_ascii_alphanumeric() && c != ':' && c != '-' && c != '+' && c != '.'
        })
    })
    .filter(|token| token.contains('T') && token.len() >= 10)
    .find_map(|token| DateTime::parse_from_rfc3339(token).ok())
    .map(|value| value.with_timezone(&Utc))
}

#[cfg(test)]
#[path = "errors_tests.rs"]
mod tests;
