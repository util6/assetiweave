use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::domain::agents::AgentConnectionCheckMode;

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct AgentConnectionCheckRequest {
    pub agent_id: String,
    pub mode: AgentConnectionCheckMode,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct AgentModelsRequest {
    pub agent_id: String,
}
