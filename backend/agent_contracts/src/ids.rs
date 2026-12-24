use std::{fmt, ops::Deref};

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::ContractValidationError;

const MAX_SLUG_CHARS: usize = 64;
const MAX_ENTITY_ID_CHARS: usize = 256;

fn validate_trimmed_non_empty(
    target: &'static str,
    raw: &str,
    max_len: usize,
) -> Result<String, ContractValidationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ContractValidationError::EmptyId {
            target: target.to_string(),
        });
    }
    if trimmed.len() > max_len {
        return Err(ContractValidationError::IdTooLong {
            target: target.to_string(),
            max_len,
            actual_len: trimmed.len(),
        });
    }
    if trimmed.contains('\0') {
        return Err(ContractValidationError::InvalidCharacters {
            target: target.to_string(),
            detail: "must not contain NUL bytes".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

fn validate_slug(target: &'static str, raw: &str) -> Result<String, ContractValidationError> {
    let trimmed = validate_trimmed_non_empty(target, raw, MAX_SLUG_CHARS)?;
    let mut bytes = trimmed.bytes();
    let Some(first) = bytes.next() else {
        return Err(ContractValidationError::EmptyId {
            target: target.to_string(),
        });
    };
    if !first.is_ascii_alphabetic() {
        return Err(ContractValidationError::InvalidCharacters {
            target: target.to_string(),
            detail: "must start with an ASCII letter".to_string(),
        });
    }
    if !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return Err(ContractValidationError::InvalidCharacters {
            target: target.to_string(),
            detail: "may only contain ASCII letters, digits, '-' or '_'".to_string(),
        });
    }
    Ok(trimmed)
}

macro_rules! define_entity_id {
    ($(#[$meta:meta])* $name:ident, $kind:expr) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Parses and validates a trimmed non-empty identifier.
            pub fn parse(value: impl AsRef<str>) -> Result<Self, ContractValidationError> {
                validate_trimmed_non_empty($kind, value.as_ref(), MAX_ENTITY_ID_CHARS).map(Self)
            }

            /// Returns the identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Consumes the wrapper and returns the inner string.
            pub fn into_inner(self) -> String {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Deref for $name {
            type Target = str;

            fn deref(&self) -> &Self::Target {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = ContractValidationError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::parse(value)
            }
        }

        impl TryFrom<&str> for $name {
            type Error = ContractValidationError;

            fn try_from(value: &str) -> Result<Self, Self::Error> {
                Self::parse(value)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                let raw = String::deserialize(deserializer)?;
                Self::parse(raw).map_err(serde::de::Error::custom)
            }
        }
    };
}

/// Account-scoped provider instance identifier (primary routing key across sessions, models, and credentials).
#[derive(Clone, Debug, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct ProviderInstanceId(String);

impl ProviderInstanceId {
    /// Parses and validates a provider instance slug (`^[a-zA-Z][a-zA-Z0-9_-]*$`, max 64 chars).
    pub fn parse(value: impl AsRef<str>) -> Result<Self, ContractValidationError> {
        validate_slug("ProviderInstanceId", value.as_ref()).map(Self)
    }

    /// Returns the default instance identifier derived from a [`DriverKind`].
    pub fn default_for_driver(driver: &DriverKind) -> Self {
        Self(driver.as_str().to_string())
    }

    /// Returns the instance identifier as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consumes the wrapper and returns the inner string.
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl fmt::Display for ProviderInstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ProviderInstanceId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Deref for ProviderInstanceId {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl TryFrom<String> for ProviderInstanceId {
    type Error = ContractValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl TryFrom<&str> for ProviderInstanceId {
    type Error = ContractValidationError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::parse(value)
    }
}

impl<'de> Deserialize<'de> for ProviderInstanceId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

define_entity_id!(
    /// Application-owned conversation thread identifier.
    ThreadId,
    "ThreadId"
);
define_entity_id!(
    /// Application-owned turn identifier within a thread.
    TurnId,
    "TurnId"
);
define_entity_id!(
    /// Idempotent orchestration command identifier.
    CommandId,
    "CommandId"
);
define_entity_id!(
    /// Persistent control-plane environment identifier.
    EnvironmentId,
    "EnvironmentId"
);
define_entity_id!(
    /// Unique identifier of an orchestration domain event.
    EventId,
    "EventId"
);
define_entity_id!(
    /// Application-owned execution run identifier.
    RunId,
    "RunId"
);
define_entity_id!(
    /// Conversation message identifier.
    MessageId,
    "MessageId"
);
define_entity_id!(
    /// Turn item identifier (tool call, plan, reasoning, notice, etc.).
    ItemId,
    "ItemId"
);
define_entity_id!(
    /// Live provider session handle identifier.
    ProviderSessionId,
    "ProviderSessionId"
);
define_entity_id!(
    /// Provider-scoped thread reference identifier (never matched globally without provider/instance scope).
    ProviderThreadId,
    "ProviderThreadId"
);
define_entity_id!(
    /// Provider-scoped turn reference identifier.
    ProviderTurnId,
    "ProviderTurnId"
);
define_entity_id!(
    /// Interactive runtime request (approval or user input question) identifier.
    RuntimeRequestId,
    "RuntimeRequestId"
);
define_entity_id!(
    /// Subagent execution node identifier.
    SubagentId,
    "SubagentId"
);
define_entity_id!(
    /// Git checkpoint identifier.
    CheckpointId,
    "CheckpointId"
);
define_entity_id!(
    /// Portable context handoff record identifier.
    ContextHandoffId,
    "ContextHandoffId"
);
define_entity_id!(
    /// Auto-failover pool identifier.
    FailoverPoolId,
    "FailoverPoolId"
);
define_entity_id!(
    /// Multi-account team workspace identifier.
    TeamWorkspaceId,
    "TeamWorkspaceId"
);
define_entity_id!(
    /// Multi-account team member slot identifier.
    TeamSlotId,
    "TeamSlotId"
);

/// Provider driver family identifier, with first-party variants and open forward-compatible extensions.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DriverKind {
    /// First-party Antigravity ACP flavor driver.
    Antigravity,
    /// First-party Codex App Server native driver.
    Codex,
    /// First-party Claude Code native driver.
    Claude,
    /// First-party CodeBuddy ACP driver.
    ///
    /// Owns the per-instance in-memory `CODEBUDDY_AUTH_TOKEN` injection, the region-aware
    /// `CODEBUDDY_INTERNET_ENVIRONMENT` switch and the thin `CODEBUDDY_CONFIG_DIR` overlay.
    CodeBuddy,
    /// First-party OpenCode ACP driver.
    ///
    /// Owns the `XDG_CONFIG_HOME` (native, shared) / `XDG_DATA_HOME` (managed, isolated) split.
    OpenCode,
    /// First-party Direct HTTP API driver (OpenAI-family stateless inference first).
    DirectHttp,
    /// Strict generic ACP driver (registry and custom local ACP commands).
    GenericAcp,
    /// Forward-compatible open driver identifier for future extensions.
    Custom(String),
}

impl DriverKind {
    /// Parses a driver kind string, normalizing built-in canonical identifiers and preserving custom slugs.
    pub fn parse(value: impl AsRef<str>) -> Result<Self, ContractValidationError> {
        let slug = validate_slug("DriverKind", value.as_ref())?;
        Ok(match slug.as_str() {
            "antigravity" => Self::Antigravity,
            "codex" => Self::Codex,
            "claude" | "claudeAgent" | "claude_agent" | "claude-code" => Self::Claude,
            "codebuddy" | "codebuddy-code" | "codebuddy_code" => Self::CodeBuddy,
            "opencode" | "opencode-v2" => Self::OpenCode,
            "direct_http" | "direct-http" | "directHttp" | "openai_http" | "openai-http" => {
                Self::DirectHttp
            }
            "generic_acp" | "genericAcp" | "generic-acp" | "acpRegistry" => Self::GenericAcp,
            _ => Self::Custom(slug),
        })
    }

    /// Returns the canonical wire string for this driver kind.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::CodeBuddy => "codebuddy",
            Self::OpenCode => "opencode",
            Self::DirectHttp => "direct_http",
            Self::GenericAcp => "generic_acp",
            Self::Custom(slug) => slug.as_str(),
        }
    }

    /// Returns a human-readable display name for UI labels.
    pub fn display_name(&self) -> &str {
        match self {
            Self::Antigravity => "Antigravity",
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::CodeBuddy => "CodeBuddy",
            Self::OpenCode => "OpenCode",
            Self::DirectHttp => "Direct HTTP API",
            Self::GenericAcp => "Generic ACP",
            Self::Custom(slug) => slug.as_str(),
        }
    }

    /// Returns true if this driver is one of the built-in first-party or generic drivers.
    pub fn is_builtin(&self) -> bool {
        !matches!(self, Self::Custom(_))
    }
}

impl fmt::Display for DriverKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for DriverKind {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DriverKind {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for DriverKind {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("DriverKind")
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}

/// Portable path anchor string per ADR-0020 (e.g. `~/...`, `@config/...`, `@local-data/...`).
///
/// This type validates syntax only (trimmed non-empty, no NUL bytes) and performs zero filesystem I/O.
#[derive(Clone, Debug, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct PortablePath(String);

impl PortablePath {
    const ANCHOR_PREFIXES: [&'static str; 5] = ["~", "@config", "@local-data", "@data", "@cache"];

    /// Parses and validates a non-empty portable path string without touching the filesystem.
    pub fn parse(value: impl AsRef<str>) -> Result<Self, ContractValidationError> {
        let trimmed = value.as_ref().trim();
        if trimmed.is_empty() {
            return Err(ContractValidationError::EmptyId {
                target: "PortablePath".to_string(),
            });
        }
        if trimmed.contains('\0') {
            return Err(ContractValidationError::InvalidCharacters {
                target: "PortablePath".to_string(),
                detail: "must not contain NUL bytes".to_string(),
            });
        }
        Ok(Self(trimmed.replace('\\', "/")))
    }

    /// Returns the stored portable path string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns true when the path begins with a recognized ADR-0020 anchor prefix.
    pub fn is_anchored(&self) -> bool {
        Self::ANCHOR_PREFIXES.iter().any(|prefix| {
            self.0 == *prefix
                || self
                    .0
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

impl fmt::Display for PortablePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for PortablePath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for PortablePath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
#[path = "ids_tests.rs"]
mod tests;
