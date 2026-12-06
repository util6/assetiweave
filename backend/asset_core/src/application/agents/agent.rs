use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionTarget, AgentTargetSummary, ModelDescriptor,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::application::prelude::*;
use crate::backend::application::AppResult;
use crate::backend::domain::agents::{
    ActionId, AgentCatalogEntry, AgentConnectionCheckMode, AgentId, DeclaredAgentCapabilities,
};
use crate::backend::infrastructure::agent_execution::{
    AgentConnectionResult, AgentModelOption, AgentModelsResult,
};

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct AgentConnectionCheckRequest {
    pub agent_id: String,
    pub mode: AgentConnectionCheckMode,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct AgentModelsRequest {
    pub agent_id: String,
}

/// Agent-facing projection of the provider control plane.
///
/// These four capabilities are the narrow surface legacy consumers (card
/// translation, prompt optimization, Memory) read while the old agent-market UI
/// is still present. They no longer touch `AgentRuntimeManager`,
/// `agent_installations`, or the static catalog: every answer now comes from the
/// single injected [`agent_contracts::AgentExecutionPort`], so the legacy market
/// tables can be retired without breaking these callers.
impl AppService {
    pub fn list_agent_catalog(&self) -> AppResult<Vec<AgentCatalogEntry>> {
        Ok(self
            .agent_execution_port
            .list_available_targets()
            .into_iter()
            .map(catalog_entry_from_target)
            .collect())
    }

    pub async fn check_agent_connection(
        &self,
        params: AgentConnectionCheckRequest,
    ) -> AppResult<AgentConnectionResult> {
        let agent_id = AgentId::parse(params.agent_id)?;
        let target = AgentExecutionTarget::for_legacy_agent(agent_id.as_str());
        let snapshot = match params.mode {
            AgentConnectionCheckMode::Installation => {
                self.agent_execution_port.check_availability_cached(&target)
            }
            AgentConnectionCheckMode::Connection => {
                self.agent_execution_port.check_connection(&target).await
            }
        };
        Ok(connection_result_from_snapshot(
            agent_id.as_str(),
            &snapshot,
        ))
    }

    pub async fn list_agent_models(
        &self,
        params: AgentModelsRequest,
    ) -> AppResult<AgentModelsResult> {
        let agent_id = AgentId::parse(params.agent_id)?;
        let target = AgentExecutionTarget::for_legacy_agent(agent_id.as_str());
        match self.agent_execution_port.discover_models(&target).await {
            Ok(models) => Ok(AgentModelsResult {
                agent_id: agent_id.to_string(),
                available: true,
                current_model_id: models
                    .iter()
                    .find(|model| model.is_default)
                    .map(|model| model.slug.clone()),
                models: models.iter().map(model_option_from_descriptor).collect(),
                error_code: None,
                error: None,
            }),
            Err(error) => Ok(AgentModelsResult {
                agent_id: agent_id.to_string(),
                available: false,
                models: Vec::new(),
                current_model_id: None,
                error_code: Some(error.code().to_string()),
                error: Some(error.to_string()),
            }),
        }
    }

    pub async fn cancel_agent_model_probe(&self, agent_id: String) -> AppResult<()> {
        // The provider control plane owns model-discovery coalescing and has no
        // per-caller probe handle to release, so this is a validated no-op that
        // preserves the command contract for the transitional UI.
        AgentId::parse(agent_id)?;
        Ok(())
    }

    pub fn resolve_available_agent_for(
        &self,
        action: &ActionId,
    ) -> AppResult<(AgentId, Option<String>)> {
        let settings = self.app_settings_value();
        let (agent_id, model) =
            crate::backend::application::agents::composition::resolve_agent_for(action, &settings)?;
        let targets = self.agent_execution_port.list_available_targets();
        if targets
            .iter()
            .any(|target| target_matches_agent(target, agent_id.as_str()))
        {
            return Ok((agent_id, model));
        }
        if let Some(first_available) = targets.into_iter().find(|target| target.available) {
            if let Ok(fallback_id) = AgentId::parse(&first_available.target_id) {
                tracing::warn!(
                    action = %action.as_str(),
                    configured_agent = %agent_id.as_str(),
                    fallback_agent = %fallback_id.as_str(),
                    "Configured agent is not available in the control plane; falling back to the first available target"
                );
                return Ok((fallback_id, None));
            }
        }
        Ok((agent_id, model))
    }
}

fn target_matches_agent(target: &AgentTargetSummary, agent_id: &str) -> bool {
    target.target_id == agent_id
        || target
            .provider_instance_id
            .as_ref()
            .is_some_and(|instance_id| instance_id.as_str() == agent_id)
}

fn catalog_entry_from_target(target: AgentTargetSummary) -> AgentCatalogEntry {
    AgentCatalogEntry {
        id: target.target_id,
        display_name: target.display_name,
        command: String::new(),
        args: Vec::new(),
        availability_command: String::new(),
        protocol: "acp".to_string(),
        capabilities: DeclaredAgentCapabilities::default(),
    }
}

fn connection_result_from_snapshot(
    agent_id: &str,
    snapshot: &AgentAvailabilitySnapshot,
) -> AgentConnectionResult {
    AgentConnectionResult {
        agent_id: agent_id.to_string(),
        available: snapshot.available,
        installed: snapshot.installed,
        connected: snapshot.connected,
        version: snapshot.version.clone(),
        connection_method: None,
        error_code: snapshot.error_code.clone(),
        error: snapshot.error.clone(),
        installation_status: None,
        runtime_status: None,
        protocol_status: None,
        execution_ready: snapshot.available && snapshot.connected,
        health_stale: false,
    }
}

fn model_option_from_descriptor(model: &ModelDescriptor) -> AgentModelOption {
    AgentModelOption {
        id: model.slug.clone(),
        label: model.name.clone(),
        description: model.badge.clone(),
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
