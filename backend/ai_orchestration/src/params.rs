//! Control-plane request parameters for `ai_orchestration`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Parameters for `get_capability_schema`.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySchemaParams {
    pub capability_id: String,
}

/// Parameters for `run_capability`.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityRunParams {
    pub capability_id: String,
    #[serde(default)]
    pub input: serde_json::Value,
}
