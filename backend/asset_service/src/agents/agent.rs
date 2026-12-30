use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MAX_AGENT_ID_BYTES: usize = 64;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct AgentId(String);

impl AgentId {
    pub fn parse(value: impl Into<String>) -> Result<Self, AgentDefinitionError> {
        let value = value.into();
        let value = value.trim();
        let valid = !value.is_empty()
            && value.len() <= MAX_AGENT_ID_BYTES
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
            });
        if !valid {
            return Err(AgentDefinitionError::InvalidId(
                "agent id must contain 1 to 64 lowercase ASCII letters, digits, '-' or '_'"
                    .to_string(),
            ));
        }
        Ok(Self(value.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AgentDefinitionError {
    InvalidId(String),
}

impl fmt::Display for AgentDefinitionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidId(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for AgentDefinitionError {}

#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct DeclaredAgentCapabilities {
    pub text_prompt: bool,
    pub resume: bool,
    pub history_replay: bool,
    /// The Agent can publish live Session Events for the current turn.
    pub live_events: bool,
    /// The Agent can replay thought/tool history with provider fidelity.
    pub rich_history_replay: bool,
    pub resume_args: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentConnectionCheckMode {
    Installation,
    Connection,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AgentCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub command: String,
    pub args: Vec<String>,
    pub availability_command: String,
    pub protocol: String,
    pub capabilities: DeclaredAgentCapabilities,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AgentConnectionResult {
    pub agent_id: String,
    pub available: bool,
    pub installed: bool,
    pub connected: bool,
    pub version: Option<String>,
    pub connection_method: Option<String>,
    pub error_code: Option<String>,
    pub error: Option<String>,
    pub installation_status: Option<String>,
    pub runtime_status: Option<String>,
    pub protocol_status: Option<String>,
    pub execution_ready: bool,
    pub health_stale: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AgentModelOption {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AgentModelsResult {
    pub agent_id: String,
    pub available: bool,
    pub models: Vec<AgentModelOption>,
    pub current_model_id: Option<String>,
    pub error_code: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct AgentConnectionCheckRequest {
    pub agent_id: String,
    pub mode: AgentConnectionCheckMode,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct AgentModelsRequest {
    pub agent_id: String,
}
