//! Antigravity authentication configuration and method semantics.

use agent_contracts::{ProviderError, ProviderInstanceConfig};
use serde::{Deserialize, Serialize};

/// Native Antigravity sign-in method.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum AntigravityAuthMethod {
    /// Personal Google OAuth through the browser (or pasted authorization code).
    #[default]
    OAuthPersonal,
    /// Gemini Enterprise OAuth scoped to a GCP project and location.
    OAuthBusiness,
    /// Gemini API key credential.
    GeminiApiKey,
    /// Google Agent Platform credential (API key or GCP project pair).
    AgentPlatform,
}

impl AntigravityAuthMethod {
    /// Parses a wire auth-method identifier.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "oauth-personal" => Some(Self::OAuthPersonal),
            "oauth-business" => Some(Self::OAuthBusiness),
            "gemini-api-key" => Some(Self::GeminiApiKey),
            "agent-platform" => Some(Self::AgentPlatform),
            _ => None,
        }
    }

    /// Returns the canonical wire identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OAuthPersonal => "oauth-personal",
            Self::OAuthBusiness => "oauth-business",
            Self::GeminiApiKey => "gemini-api-key",
            Self::AgentPlatform => "agent-platform",
        }
    }

    /// Returns the human-readable account label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::OAuthPersonal => "Google account",
            Self::OAuthBusiness => "Gemini Enterprise",
            Self::GeminiApiKey => "Gemini API key",
            Self::AgentPlatform => "Agent Platform",
        }
    }

    /// Returns true when sign-in runs through a Google browser OAuth flow.
    pub const fn uses_browser(self) -> bool {
        matches!(self, Self::OAuthPersonal | Self::OAuthBusiness)
    }

    /// Returns true when usage limits can be read from Google quota endpoints.
    pub const fn supports_usage_query(self) -> bool {
        self.uses_browser()
    }

    /// Returns true when the method carries a plain API key.
    pub const fn uses_api_key(self) -> bool {
        matches!(self, Self::GeminiApiKey | Self::AgentPlatform)
    }
}

/// Resolved Antigravity authentication settings for one account instance.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AntigravityAuthConfig {
    pub auth_method: AntigravityAuthMethod,
    pub api_key: String,
    pub gcp_project: String,
    pub gcp_location: String,
}

impl AntigravityAuthConfig {
    /// Creates the default personal Google OAuth configuration.
    pub fn personal() -> Self {
        Self {
            auth_method: AntigravityAuthMethod::OAuthPersonal,
            ..Self::default()
        }
    }

    /// Extracts Antigravity settings from an instance configuration's forward-compatible payload.
    pub fn from_instance_config(config: &ProviderInstanceConfig) -> Result<Self, ProviderError> {
        let payload = config
            .driver_config
            .as_ref()
            .and_then(|value| value.as_object());
        let raw_method = payload
            .and_then(|object| object.get("auth_method"))
            .and_then(|value| value.as_str())
            .map(str::to_string)
            .or_else(|| {
                config.auth_method.as_deref().map(|raw| {
                    if raw.trim() == "oauth" {
                        AntigravityAuthMethod::OAuthPersonal.as_str().to_string()
                    } else {
                        raw.to_string()
                    }
                })
            })
            .unwrap_or_else(|| AntigravityAuthMethod::OAuthPersonal.as_str().to_string());
        let Some(auth_method) = AntigravityAuthMethod::parse(&raw_method) else {
            return Err(ProviderError::Validation {
                message: format!("unknown Antigravity auth method '{raw_method}'"),
            });
        };
        let string_field = |name: &str| {
            payload
                .and_then(|object| object.get(name))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let mut api_key = string_field("api_key");
        if api_key.is_empty() {
            api_key = config
                .env_overrides
                .iter()
                .find(|entry| entry.name.eq_ignore_ascii_case("GEMINI_API_KEY"))
                .map(|entry| entry.value.trim().to_string())
                .unwrap_or_default();
        }
        Ok(Self {
            auth_method,
            api_key,
            gcp_project: string_field("gcp_project"),
            gcp_location: string_field("gcp_location"),
        })
    }

    /// Returns a user-facing configuration problem, or `None` when the method is complete.
    pub fn config_issue(&self) -> Option<String> {
        match self.auth_method {
            AntigravityAuthMethod::OAuthPersonal => None,
            AntigravityAuthMethod::OAuthBusiness => {
                if self.gcp_project.is_empty() || self.gcp_location.is_empty() {
                    Some(
                        "Gemini Enterprise needs a GCP project and location in the Antigravity provider settings."
                            .to_string(),
                    )
                } else {
                    None
                }
            }
            AntigravityAuthMethod::GeminiApiKey => {
                if self.api_key.is_empty() {
                    Some("Enter a Gemini API key in the Antigravity provider settings.".to_string())
                } else {
                    None
                }
            }
            AntigravityAuthMethod::AgentPlatform => {
                if self.api_key.is_empty()
                    && (self.gcp_project.is_empty() || self.gcp_location.is_empty())
                {
                    Some(
                        "Agent Platform needs an API key, or a GCP project and location, in the Antigravity provider settings."
                            .to_string(),
                    )
                } else {
                    None
                }
            }
        }
    }

    /// Returns the environment variable carrying this method's API key, when applicable.
    pub fn credential_env(&self) -> Option<(&'static str, &str)> {
        if self.api_key.is_empty() {
            return None;
        }
        match self.auth_method {
            AntigravityAuthMethod::GeminiApiKey => Some(("GEMINI_API_KEY", &self.api_key)),
            AntigravityAuthMethod::AgentPlatform => Some(("GOOGLE_API_KEY", &self.api_key)),
            AntigravityAuthMethod::OAuthPersonal | AntigravityAuthMethod::OAuthBusiness => None,
        }
    }

    /// Renders the profile `settings.json` payload.
    ///
    /// The auth type lets a native sign-out clear only the selected method's credentials.
    pub fn profile_settings_json(&self) -> String {
        let mut root = serde_json::Map::new();
        root.insert(
            "auth".to_string(),
            serde_json::json!({ "type": self.auth_method.as_str() }),
        );
        let mut gcp = serde_json::Map::new();
        if !self.gcp_project.is_empty() {
            gcp.insert(
                "project".to_string(),
                serde_json::Value::String(self.gcp_project.clone()),
            );
        }
        if !self.gcp_location.is_empty() {
            gcp.insert(
                "location".to_string(),
                serde_json::Value::String(self.gcp_location.clone()),
            );
        }
        if !gcp.is_empty() {
            root.insert("gcp".to_string(), serde_json::Value::Object(gcp));
        }
        let mut rendered =
            serde_json::to_string(&serde_json::Value::Object(root)).unwrap_or_else(|_| {
                format!(
                    "{{\"auth\":{{\"type\":\"{}\"}}}}",
                    self.auth_method.as_str()
                )
            });
        rendered.push('\n');
        rendered
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
