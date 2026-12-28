//! Declarative 3-element capability contract (`Tools × Flow × Contract`).

use agent_contracts::AiBusinessSlot;
use asset_core::contracts::CliCommandRule;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::types::{CapabilityId, CapabilitySummaryView, ExecutionShape};

/// Expected output format and JSON Schema contract enforced by deterministic verification.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputContract {
    pub schema_name: String,
    pub json_schema: serde_json::Value,
    pub expect_json: bool,
}

impl OutputContract {
    pub fn plain_text(schema_name: impl Into<String>, json_schema: serde_json::Value) -> Self {
        Self {
            schema_name: schema_name.into(),
            json_schema,
            expect_json: false,
        }
    }

    pub fn json_schema(schema_name: impl Into<String>, json_schema: serde_json::Value) -> Self {
        Self {
            schema_name: schema_name.into(),
            json_schema,
            expect_json: true,
        }
    }
}

/// Complete declarative contract registered for one internal AI capability.
#[derive(Clone, Debug)]
pub struct CapabilityContract {
    pub id: CapabilityId,
    pub display_name: String,
    pub description: String,
    pub default_slot: AiBusinessSlot,
    pub shape: ExecutionShape,
    /// Exact `aiwc` subcommand allowlist (empty for pure transforms).
    pub tools: Vec<CliCommandRule>,
    /// Version tag for the immutable system guidance template.
    pub guidance_version: String,
    pub output_contract: OutputContract,
    /// Upper bound on bounded in-session repair turns for format/invariant violations.
    pub max_repair_attempts: u8,
    pub requires_run_ledger: bool,
}

impl CapabilityContract {
    pub fn to_summary(&self) -> CapabilitySummaryView {
        CapabilitySummaryView {
            id: self.id.as_str().to_string(),
            display_name: self.display_name.clone(),
            description: self.description.clone(),
            default_slot: self.default_slot,
            shape: self.shape,
            guidance_version: self.guidance_version.clone(),
            max_repair_attempts: self.max_repair_attempts,
            requires_run_ledger: self.requires_run_ledger,
            allowed_tools: self.tools.clone(),
        }
    }
}
