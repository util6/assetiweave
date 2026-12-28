use crate::agents::{bindings_view, resolve_binding, AiBusinessBindingsView, ResolvedAiBinding};
use crate::agents::{AgentConnectionCheckRequest, AgentModelsRequest};
use crate::AppService;
use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionTarget, AgentTargetSummary, AiBusinessSlot,
    ModelDescriptor,
};
use agent_engine::domain::{
    AgentCatalogEntry, AgentConnectionCheckMode, AgentId, DeclaredAgentCapabilities,
};
use agent_engine::infrastructure::agent_execution::{
    AgentConnectionResult, AgentModelOption, AgentModelsResult,
};
use asset_core::contracts::{AppError, AppResult};

fn parse_agent_id(value: String) -> AppResult<AgentId> {
    match AgentId::parse(value) {
        Ok(agent_id) => Ok(agent_id),
        Err(error) => Err(AppError::Validation(error.to_string())),
    }
}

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
        let agent_id = parse_agent_id(params.agent_id)?;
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
        let agent_id = parse_agent_id(params.agent_id)?;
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
        parse_agent_id(agent_id)?;
        Ok(())
    }

    /// Reads the full「AI 业务绑定」view: four slots, their declared capability gates, the
    /// persisted binding, and every control-plane instance with its slot-specific verdict.
    pub async fn ai_business_bindings(&self) -> AppResult<AiBusinessBindingsView> {
        let settings = asset_core::runtime::app_settings::BackendSettings::from_value(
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
        let settings = asset_core::runtime::app_settings::BackendSettings::from_value(
            &self.app_settings_value(),
        )?;
        let candidates = port.list_binding_candidates().await;
        resolve_binding(&settings, slot, &candidates)
    }

    pub async fn resolve_recall_assignment(&self) -> AppResult<(AgentId, Option<String>)> {
        let (instance_id, model) = self.memory.resolve_recall_assignment().await?;
        let agent_id = AgentId::parse(instance_id.as_str())
            .map_err(|error| AppError::Validation(error.to_string()))?;
        Ok((agent_id, model))
    }

    /// Executes one configured stateless AI business slot (`OneShot`) without exposing provider
    /// internals (instance, model, or wire protocol) to external callers such as `aiwc ai run`.
    pub async fn run_ai_slot(
        &self,
        slot: AiBusinessSlot,
        prompt: String,
    ) -> AppResult<agent_contracts::AgentExecutionResponse> {
        if prompt.trim().is_empty() {
            return Err(AppError::Validation(
                "AI prompt cannot be empty.".to_string(),
            ));
        }
        if slot.workload_class() != agent_contracts::AiWorkloadClass::StatelessEphemeral {
            return Err(AppError::Validation(format!(
                "slot '{}' is stateful and cannot be invoked through run_ai_slot; use a stateless slot",
                slot.as_str()
            )));
        }
        let resolved = self.resolve_ai_binding(slot).await?;
        let request = agent_contracts::AgentExecutionRequest {
            execution_id: format!("cli-ai-{}", uuid::Uuid::new_v4()),
            target: AgentExecutionTarget::for_instance(resolved.instance_id)
                .with_model(resolved.model),
            purpose: slot.purpose(),
            mode: agent_contracts::AgentExecutionMode::OneShot,
            prompt,
            structured_input: None,
            limits: agent_contracts::AgentExecutionLimits::default(),
            recall_tools: None,
            extra_env: Default::default(),
            approval_hook: None,
            cancellation: agent_contracts::ExecutionCancellation::new(),
            observer: None,
        };
        self.agent_execution_port
            .execute(request)
            .await
            .map_err(|error| AppError::Domain {
                code: error.code().to_string(),
                message: error.to_string(),
                retryable: error.retryable(),
                details: None,
            })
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
