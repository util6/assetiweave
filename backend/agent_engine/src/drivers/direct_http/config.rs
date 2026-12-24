//! Validated connection configuration for [`super::DirectHttpDriver`].

use std::fmt;

use agent_contracts::{InferenceWireApi, ProviderError, ProviderInstanceConfig};
use url::Url;

/// Default base URL when no override is configured.
pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";

/// Default per-request HTTP timeout when neither the request nor instance sets one.
pub const DEFAULT_HTTP_TIMEOUT_MS: u64 = 120_000;

/// Environment variable carrying the optional bearer API key (decrypted in memory only).
pub const OPENAI_API_KEY_ENV: &str = "OPENAI_API_KEY";

/// Environment variable fallback for the OpenAI-compatible base URL.
pub const OPENAI_BASE_URL_ENV: &str = "OPENAI_BASE_URL";

/// Parsed connection configuration for one Direct HTTP API instance.
#[derive(Clone, Eq, PartialEq)]
pub struct DirectHttpConfig {
    /// Normalized base URL without trailing slash (e.g. `https://api.openai.com/v1`).
    pub base_url: String,
    /// OpenAI wire dialect (`openai_chat` or `openai_responses`).
    pub wire_api: InferenceWireApi,
    /// Optional bearer token (empty allowed for local servers such as Ollama).
    pub api_key: Option<String>,
    /// Optional instance-level timeout in milliseconds.
    pub timeout_ms: Option<u64>,
}

impl fmt::Debug for DirectHttpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectHttpConfig")
            .field("base_url", &self.base_url)
            .field("wire_api", &self.wire_api)
            .field("has_api_key", &self.api_key.is_some())
            .field("timeout_ms", &self.timeout_ms)
            .finish()
    }
}

impl DirectHttpConfig {
    /// Parses and validates configuration from an effective [`ProviderInstanceConfig`].
    pub fn from_instance_config(config: &ProviderInstanceConfig) -> Result<Self, ProviderError> {
        let obj = config.driver_config.as_ref().and_then(|v| v.as_object());

        let env_base_url = config
            .env_overrides
            .iter()
            .find(|var| var.name == OPENAI_BASE_URL_ENV)
            .map(|var| var.value.trim())
            .filter(|v| !v.is_empty());

        let raw_base_url = obj
            .and_then(|m| m.get("baseUrl").or_else(|| m.get("base_url")))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .or(env_base_url)
            .unwrap_or(DEFAULT_OPENAI_BASE_URL);

        let base_url = validate_base_url(raw_base_url)?;

        let wire_api = match obj
            .and_then(|m| m.get("wireApi").or_else(|| m.get("wire_api")))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            Some(raw) => InferenceWireApi::parse(raw).ok_or_else(|| ProviderError::Validation {
                message: format!(
                    "unsupported Direct HTTP wireApi '{raw}'; expected 'openai_chat' or 'openai_responses'"
                ),
            })?,
            None => InferenceWireApi::OpenAiChatCompletions,
        };

        let api_key = config
            .env_overrides
            .iter()
            .find(|var| var.name == OPENAI_API_KEY_ENV)
            .map(|var| var.value.trim().to_string())
            .filter(|v| !v.is_empty());

        let timeout_ms = obj
            .and_then(|m| m.get("timeoutMs").or_else(|| m.get("timeout_ms")))
            .and_then(|v| v.as_u64())
            .filter(|ms| *ms > 0);

        Ok(Self {
            base_url,
            wire_api,
            api_key,
            timeout_ms,
        })
    }

    /// Returns `{base_url}/{path}` without double slashes.
    pub fn endpoint(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.base_url.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    /// Resolves effective timeout combining request and instance overrides.
    pub fn effective_timeout_ms(&self, request_timeout_ms: u64) -> u64 {
        if let Some(instance_ms) = self.timeout_ms {
            if request_timeout_ms > 0 {
                request_timeout_ms.min(instance_ms)
            } else {
                instance_ms
            }
        } else if request_timeout_ms > 0 {
            request_timeout_ms.min(DEFAULT_HTTP_TIMEOUT_MS * 5)
        } else {
            DEFAULT_HTTP_TIMEOUT_MS
        }
    }
}

/// Validates an HTTP/HTTPS endpoint base URL and strips trailing slashes.
pub fn validate_base_url(raw: &str) -> Result<String, ProviderError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ProviderError::Validation {
            message: "Direct HTTP base URL must not be empty".to_string(),
        });
    }
    let parsed = Url::parse(trimmed).map_err(|error| ProviderError::Validation {
        message: format!("invalid Direct HTTP base URL '{trimmed}': {error}"),
    })?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ProviderError::Validation {
            message: format!("Direct HTTP base URL '{trimmed}' must use http:// or https://"),
        });
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(ProviderError::Validation {
            message: format!("Direct HTTP base URL '{trimmed}' must include a host"),
        });
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
