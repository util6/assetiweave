use std::sync::Arc;

use agent_contracts::AiBusinessSlot;

use crate::backend::{
    application::agents::resolve_binding,
    application::prelude::*,
    application::AppResult as RuntimeAppResult,
    infrastructure::agent_execution::{
        execute_bound_via_port, AgentSessionMode, AiExecutionCancellation, AiExecutionError,
        AiExecutionLimits, AiExecutionProgressSink, AiExecutionPurpose, AiExecutionRequest,
        AiExecutionResult,
    },
};

mod types;
mod workflow;

pub use types::*;
pub use workflow::*;

/// A card translation that has already been bound to a concrete runtime instance.
pub type PreparedConversationCardTranslation = (
    crate::backend::domain::agents::AgentId,
    String,
    Option<String>,
);

impl AppService {
    pub async fn prepare_conversation_card_translation(
        &self,
        params: ConversationTranslationRequest,
    ) -> RuntimeAppResult<PreparedConversationCardTranslation> {
        validate_translation_prompt(&params.prompt)?;
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await?;
        let agent_id = crate::backend::domain::agents::AgentId::parse(binding.instance_id.as_str())
            .map_err(|error| {
                crate::backend::application::AppError::Validation(error.to_string())
            })?;
        Ok((agent_id, params.prompt.trim().to_string(), binding.model))
    }

    pub async fn execute_prepared_conversation_card_translation(
        &self,
        prepared: PreparedConversationCardTranslation,
        execution_id: String,
        cancellation: AiExecutionCancellation,
        progress: Option<Arc<dyn AiExecutionProgressSink>>,
    ) -> Result<AiExecutionResult, AiExecutionError> {
        let (instance_id, prompt, model) = prepared;
        execute_bound_via_port(
            self.agent_execution_port.as_ref(),
            AiExecutionRequest {
                execution_id,
                agent_id: instance_id,
                purpose: AiExecutionPurpose::Translation,
                session_mode: AgentSessionMode::OneShot,
                prompt,
                model,
                limits: AiExecutionLimits::default(),
                cancellation,
                progress,
                tenant_id: None,
                execution_context_key: None,
                binding: None,
                replay: false,
                restore_only: false,
                recall_tools: None,
                account: None,
            },
        )
        .await
    }

    pub async fn check_translation_availability(&self) -> RuntimeAppResult<ActionAvailability> {
        Ok(self
            .slot_availability(AiBusinessSlot::TranslationCard)
            .await)
    }

    pub async fn check_prompt_optimization_availability(
        &self,
    ) -> RuntimeAppResult<ActionAvailability> {
        Ok(self
            .slot_availability(AiBusinessSlot::PromptOptimization)
            .await)
    }

    async fn slot_availability(&self, slot: AiBusinessSlot) -> ActionAvailability {
        match self.resolve_ai_binding(slot).await {
            Ok(binding) => binding_availability(Some(&binding), None),
            Err(error) => binding_availability(None, Some(error.to_string())),
        }
    }

    pub async fn translate_conversation_card(
        &self,
        params: ConversationTranslationRequest,
    ) -> RuntimeAppResult<ConversationTranslationResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await?;
        translate_conversation_card(self.agent_execution_port(), binding, params).await
    }

    pub async fn optimize_prompt(
        &self,
        params: PromptOptimizationRequest,
    ) -> RuntimeAppResult<PromptOptimizationResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::PromptOptimization)
            .await?;
        optimize_prompt(self.agent_execution_port(), binding, params).await
    }

    /// Lists the models of the instance bound to `translation.card`.
    pub async fn list_conversation_translation_models(
        &self,
    ) -> RuntimeAppResult<ConversationTranslationModelsResult> {
        let settings = crate::backend::infrastructure::app_settings::BackendSettings::from_value(
            &self.app_settings_value(),
        )?;
        let candidates = self.agent_execution_port.list_binding_candidates().await;
        match resolve_binding(&settings, AiBusinessSlot::TranslationCard, &candidates) {
            Ok(binding) => Ok(list_bound_models(Some(&binding), &candidates, None)),
            Err(error) => Ok(list_bound_models(
                None,
                &candidates,
                Some(error.to_string()),
            )),
        }
    }
}

#[cfg(test)]
#[path = "card_translation_tests.rs"]
mod tests;
