use std::sync::Arc;

use super::service::ConversationsService;
use crate::backend::{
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

impl ConversationsService {
    pub async fn prepare_conversation_card_translation(
        &self,
        params: ConversationTranslationRequest,
        binding: BoundSlotTarget,
    ) -> RuntimeAppResult<PreparedConversationCardTranslation> {
        validate_translation_prompt(&params.prompt)?;
        let (instance_id, model) = binding;
        let agent_id = crate::backend::domain::agents::AgentId::parse(instance_id.as_str())
            .map_err(|error| {
                crate::backend::application::AppError::Validation(error.to_string())
            })?;
        Ok((agent_id, params.prompt.trim().to_string(), model))
    }

    pub async fn execute_prepared_conversation_card_translation(
        &self,
        prepared: PreparedConversationCardTranslation,
        execution_id: String,
        cancellation: AiExecutionCancellation,
        progress: Option<Arc<dyn AiExecutionProgressSink>>,
    ) -> Result<AiExecutionResult, AiExecutionError> {
        let (instance_id, prompt, model) = prepared;
        let port = self.kernel.agent_execution_port();
        execute_bound_via_port(
            port.as_ref(),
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

    pub fn check_binding_availability(
        &self,
        binding: RuntimeAppResult<BoundSlotTarget>,
    ) -> ActionAvailability {
        match binding {
            Ok(target) => binding_availability(Some(&target), None),
            Err(error) => binding_availability(None, Some(error.to_string())),
        }
    }

    pub async fn translate_conversation_card(
        &self,
        params: ConversationTranslationRequest,
        binding: BoundSlotTarget,
    ) -> RuntimeAppResult<ConversationTranslationResult> {
        translate_conversation_card(self.kernel.agent_execution_port(), binding, params).await
    }

    pub async fn optimize_prompt(
        &self,
        params: PromptOptimizationRequest,
        binding: BoundSlotTarget,
    ) -> RuntimeAppResult<PromptOptimizationResult> {
        optimize_prompt(self.kernel.agent_execution_port(), binding, params).await
    }

    /// Lists the models of the instance bound to `translation.card`.
    pub async fn list_conversation_translation_models(
        &self,
        binding: RuntimeAppResult<BoundSlotTarget>,
    ) -> RuntimeAppResult<ConversationTranslationModelsResult> {
        let candidates = self
            .kernel
            .agent_execution_port()
            .list_binding_candidates()
            .await;
        match binding {
            Ok(target) => Ok(list_bound_models(Some(&target), &candidates, None)),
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
