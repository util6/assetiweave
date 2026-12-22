use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionTarget, AgentTargetSummary, AiBusinessSlot,
    ModelDescriptor,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::application::agents::ai_bindings::{
    bindings_view, resolve_binding, AiBusinessBindingsView, ResolvedAiBinding,
};
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult;
use crate::backend::domain::agents::{
    AgentCatalogEntry, AgentConnectionCheckMode, AgentId, DeclaredAgentCapabilities,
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
        let agent_id = AgentId::parse(params.agent_id)
            .map_err(|error| AppError::Validation(error.to_string()))?;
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
        let agent_id = AgentId::parse(params.agent_id)
            .map_err(|error| AppError::Validation(error.to_string()))?;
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
        AgentId::parse(agent_id)
            .map_err(|error| AppError::Validation(error.to_string()))?;
        Ok(())
    }

    /// Reads the full「AI 业务绑定」view: four slots, their declared capability gates, the
    /// persisted binding, and every control-plane instance with its slot-specific verdict.
    pub async fn ai_business_bindings(&self) -> AppResult<AiBusinessBindingsView> {
        let settings = crate::backend::infrastructure::app_settings::BackendSettings::from_value(
            &self.app_settings_value(),
        )?;
        let candidates = self.agent_execution_port.list_binding_candidates().await;
        Ok(bindings_view(&settings, &candidates))
    }

    /// Resolves one slot into a dispatchable binding.
    ///
    /// **Never** substitutes another instance: an unusable binding surfaces as
    /// `ai_binding_needs_repair` so the user can rebind, instead of silently spending a
    /// different (possibly paid) engine's quota.
    pub async fn resolve_ai_binding(&self, slot: AiBusinessSlot) -> AppResult<ResolvedAiBinding> {
        self.resolve_ai_binding_with_port(slot, self.agent_execution_port.as_ref())
            .await
    }

    /// Same contract as [`Self::resolve_ai_binding`], but gated against an explicit port.
    ///
    /// Callers that already hold a scoped port (the memory backfill workflow injects one for
    /// tests and for replay) must be gated by *that* port's candidates — otherwise the
    /// admission verdict would describe an instance the caller never dispatches through.
    pub async fn resolve_ai_binding_with_port(
        &self,
        slot: AiBusinessSlot,
        port: &dyn agent_contracts::AgentExecutionPort,
    ) -> AppResult<ResolvedAiBinding> {
        let settings = crate::backend::infrastructure::app_settings::BackendSettings::from_value(
            &self.app_settings_value(),
        )?;
        let candidates = port.list_binding_candidates().await;
        resolve_binding(&settings, slot, &candidates)
    }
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
