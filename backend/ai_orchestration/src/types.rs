//! Shared view models, identifiers, and error codes for `ai_orchestration`.

use std::fmt;

use agent_contracts::{
    AiBusinessSlot, InferenceStopReason, ProviderInstanceId, StructuredOutputMode, TurnUsage,
};
use asset_core::contracts::{AppError, AppResult, CliCommandRule};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Canonical domain error code emitted when a slot binding cannot be used safely.
pub const AI_BINDING_NEEDS_REPAIR_CODE: &str = "ai_binding_needs_repair";

/// Stable machine-readable identifier for an internal AI capability (e.g. `translation.card`).
#[derive(
    Clone, Debug, Deserialize, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(transparent)]
pub struct CapabilityId(String);

impl CapabilityId {
    pub fn parse(raw: impl Into<String>) -> AppResult<Self> {
        let value = raw.into();
        let trimmed = value.trim();
        if trimmed.is_empty()
            || trimmed.len() > 80
            || !trimmed
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_')
        {
            return Err(AppError::Validation(format!(
                "invalid capability id '{trimmed}'"
            )));
        }
        Ok(Self(trimmed.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CapabilityId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Execution shape classifying whether a capability needs a Run ledger or multi-turn session.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionShape {
    /// Toolless single-shot transform (no Run table row; uses lightweight TaskPipeline if >1s).
    SingleShotTransform,
    /// Multi-step bounded agentic or batch orchestration (uses main-DB Run/Task/Gate tables).
    BoundedAgentic,
    /// Interactive multi-turn capability (e.g. `memory.recall` rewritten on `aiwc` CLI).
    InteractiveSession,
}

/// Public summary view of a registered capability.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySummaryView {
    pub id: String,
    pub display_name: String,
    pub description: String,
    pub default_slot: AiBusinessSlot,
    pub shape: ExecutionShape,
    pub guidance_version: String,
    pub max_repair_attempts: u8,
    pub requires_run_ledger: bool,
    pub allowed_tools: Vec<CliCommandRule>,
}

/// Public schema projection exported for CLI, Skills, and external agents.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySchemaView {
    pub capability_id: String,
    pub guidance_version: String,
    pub input_schema: serde_json::Value,
    pub output_schema: serde_json::Value,
    pub output_schema_name: String,
}

/// Telemetry returned alongside a completed capability run.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationExecutionMeta {
    pub instance_id: ProviderInstanceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_output_mode: Option<StructuredOutputMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<InferenceStopReason>,
    pub repair_attempts: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TurnUsage>,
    pub elapsed_ms: u64,
}
