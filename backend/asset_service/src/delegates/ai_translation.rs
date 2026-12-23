use crate::conversations::{
    ActionAvailability, ConversationTranslationModelsResult, ConversationTranslationRequest,
    ConversationTranslationResult, PromptOptimizationRequest, PromptOptimizationResult,
};
use crate::AppService;
use ::conversations::validate_translation_prompt;
use agent_contracts::AiBusinessSlot;
use agent_engine::infrastructure::agent_execution::{
    execute_bound_via_port, AgentSessionMode, AiExecutionCancellation, AiExecutionError,
    AiExecutionLimits, AiExecutionProgressSink, AiExecutionPurpose, AiExecutionRequest,
    AiExecutionResult,
};
use asset_core::contracts::{AppError, AppResult};
use std::sync::Arc;

/// A card translation that has already been bound to a concrete runtime instance.
pub type PreparedConversationCardTranslation =
    (agent_engine::domain::AgentId, String, Option<String>);

impl AppService {
    pub async fn prepare_conversation_card_translation(
        &self,
        params: ConversationTranslationRequest,
    ) -> AppResult<PreparedConversationCardTranslation> {
        validate_translation_prompt(&params.prompt)?;
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await?;
        let agent_id = agent_engine::domain::AgentId::parse(binding.instance_id.as_str())
            .map_err(|error| AppError::Validation(error.to_string()))?;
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
        let port = self.agent_execution_port();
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

    pub async fn check_translation_availability(&self) -> AppResult<ActionAvailability> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await
            .map(|b| (b.instance_id, b.model));
        Ok(self.conversations.check_binding_availability(binding))
    }

    pub async fn check_prompt_optimization_availability(&self) -> AppResult<ActionAvailability> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::PromptOptimization)
            .await
            .map(|b| (b.instance_id, b.model));
        Ok(self.conversations.check_binding_availability(binding))
    }

    pub async fn translate_conversation_card(
        &self,
        params: ConversationTranslationRequest,
    ) -> AppResult<ConversationTranslationResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await?;
        self.conversations
            .translate_conversation_card(params, (binding.instance_id, binding.model))
            .await
    }

    pub async fn optimize_prompt(
        &self,
        params: PromptOptimizationRequest,
    ) -> AppResult<PromptOptimizationResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::PromptOptimization)
            .await?;
        self.conversations
            .optimize_prompt(params, (binding.instance_id, binding.model))
            .await
    }

    pub async fn list_conversation_translation_models(
        &self,
    ) -> AppResult<ConversationTranslationModelsResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await
            .map(|b| (b.instance_id, b.model));
        self.conversations
            .list_conversation_translation_models(binding)
            .await
    }
}
