use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Validation failures when parsing strongly-typed contract identifiers or DTOs.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize, Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContractValidationError {
    #[error("{target} must not be empty or whitespace-only")]
    EmptyId { target: String },
    #[error("{target} exceeds max length {max_len} (got {actual_len})")]
    IdTooLong {
        target: String,
        max_len: usize,
        actual_len: usize,
    },
    #[error("{target} has invalid characters: {detail}")]
    InvalidCharacters { target: String, detail: String },
    #[error("invalid contract value for {field}: {detail}")]
    InvalidField { field: String, detail: String },
}

/// Structured error classification across all provider drivers and runtime sessions.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize, Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProviderError {
    /// Quota or rate limit reached; preserves reset timestamp for countdowns and auto-failover pools.
    #[error("provider usage limit reached: {message}")]
    UsageLimit {
        #[schemars(with = "Option<String>")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<DateTime<Utc>>,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        verification_url: Option<String>,
    },
    /// Provider requires user authentication or re-authorization.
    #[error("provider authentication required: {message}")]
    AuthRequired {
        message: String,
        #[serde(default)]
        requires_sign_in: bool,
    },
    /// Provider executable or runtime installation could not be located or launched.
    #[error("provider runtime unavailable: {message}")]
    RuntimeUnavailable { message: String },
    /// Provider subprocess exited unexpectedly.
    #[error("provider process exited ({code:?}): {message}")]
    ProcessExited {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<String>,
        message: String,
        #[serde(default)]
        retryable: bool,
    },
    /// Wire/RPC protocol violation or unexpected transport closure.
    #[error("provider protocol error ({operation}): {message}")]
    Protocol {
        operation: String,
        message: String,
        #[serde(default)]
        retryable: bool,
    },
    /// Target provider session is stopped or detached.
    #[error("provider session stopped: {message}")]
    SessionStopped { message: String },
    /// Native provider thread is currently owned by another active process.
    #[error("provider thread already in use: {message}")]
    ThreadInUse { message: String },
    /// Caller requested a capability the provider honestly marked as unsupported.
    #[error("unsupported provider capability '{capability}': {message}")]
    UnsupportedCapability { capability: String, message: String },
    /// Request failed static contract or policy validation before provider dispatch.
    #[error("invalid provider request: {message}")]
    Validation { message: String },
    /// Operation was cancelled by user or host shutdown.
    #[error("provider operation cancelled: {message}")]
    Cancelled { message: String },
    /// Operation exceeded its deadline.
    #[error("provider operation timed out: {message}")]
    Timeout { message: String },
    /// Catch-all unclassified failure with explicit retryability flag.
    #[error("provider execution failed: {message}")]
    Other {
        message: String,
        #[serde(default)]
        retryable: bool,
    },
}

impl ProviderError {
    /// Constructs a structured [`ProviderError::UsageLimit`] error with optional reset timestamp.
    pub fn usage_limit(resets_at: Option<DateTime<Utc>>, message: impl Into<String>) -> Self {
        Self::UsageLimit {
            resets_at,
            message: message.into(),
            code: Some("usage_limit".to_string()),
            verification_url: None,
        }
    }

    /// Returns true if this error represents a quota or rate-limit exhaustion.
    pub fn is_usage_limit(&self) -> bool {
        matches!(self, Self::UsageLimit { .. })
    }

    /// Returns the reset timestamp when this error is a structured [`ProviderError::UsageLimit`].
    pub fn resets_at(&self) -> Option<DateTime<Utc>> {
        match self {
            Self::UsageLimit { resets_at, .. } => *resets_at,
            _ => None,
        }
    }

    /// Returns true if retrying the request (possibly after cooldown or reconnect) may succeed.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::UsageLimit { .. } | Self::RuntimeUnavailable { .. } | Self::Timeout { .. } => {
                true
            }
            Self::ProcessExited { retryable, .. }
            | Self::Protocol { retryable, .. }
            | Self::Other { retryable, .. } => *retryable,
            Self::AuthRequired { .. }
            | Self::SessionStopped { .. }
            | Self::ThreadInUse { .. }
            | Self::UnsupportedCapability { .. }
            | Self::Validation { .. }
            | Self::Cancelled { .. } => false,
        }
    }

    /// Returns a stable machine-readable error code string.
    pub fn error_code(&self) -> &str {
        match self {
            Self::UsageLimit { code, .. } => code.as_deref().unwrap_or("usage_limit"),
            Self::AuthRequired { .. } => "auth_required",
            Self::RuntimeUnavailable { .. } => "runtime_unavailable",
            Self::ProcessExited { .. } => "process_exited",
            Self::Protocol { .. } => "protocol_error",
            Self::SessionStopped { .. } => "session_stopped",
            Self::ThreadInUse { .. } => "thread_in_use",
            Self::UnsupportedCapability { .. } => "unsupported_capability",
            Self::Validation { .. } => "validation_error",
            Self::Cancelled { .. } => "cancelled",
            Self::Timeout { .. } => "timeout",
            Self::Other { .. } => "provider_error",
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
