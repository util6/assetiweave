use std::sync::Arc;

use agent_contracts::{
    AgentExecutionLimits, AgentExecutionMode, AgentExecutionPort, AgentExecutionPortError,
    AgentExecutionPurpose, AgentExecutionRequest, AgentExecutionTarget, ExecutionCancellation,
    ProviderInstanceId,
};

use agent_engine::infrastructure::agent_execution::AiExecutionError;
use asset_core::contracts::{AppError, AppResult};

use super::types::{
    validate_translation_prompt, ActionAvailability, ConversationTranslationModelsResult,
    ConversationTranslationProvider, ConversationTranslationRequest, ConversationTranslationResult,
    PromptOptimizationRequest, PromptOptimizationResult,
};

/// Resolved AI slot target passed into `card_translation` without depending on `application::agents`.
pub type BoundSlotTarget = (ProviderInstanceId, Option<String>);

/// Availability probe for one AI business slot.
///
/// The answer is the resolved binding's own state. It never reports "available" because
/// *some* other instance happens to work — a slot whose binding needs repair stays
/// unavailable until the user rebinds it.
pub fn binding_availability(
    binding: Option<&BoundSlotTarget>,
    error: Option<String>,
) -> ActionAvailability {
    match binding {
        Some((instance_id, _)) => ActionAvailability {
            available: true,
            agent_id: Some(instance_id.to_string()),
            installed: true,
            version: None,
            error: None,
        },
        None => ActionAvailability {
            available: false,
            agent_id: None,
            installed: false,
            version: None,
            error: error.or_else(|| Some("ai_binding_needs_repair".to_string())),
        },
    }
}

pub async fn translate_conversation_card(
    port: Arc<dyn AgentExecutionPort>,
    binding: BoundSlotTarget,
    params: ConversationTranslationRequest,
) -> AppResult<ConversationTranslationResult> {
    validate_translation_prompt(&params.prompt)?;
    match params.provider {
        ConversationTranslationProvider::Cli => {
            execute_agent_translation(
                port,
                binding,
                params.prompt,
                AgentExecutionPurpose::Translation,
                AgentExecutionLimits::default(),
            )
            .await
        }
        ConversationTranslationProvider::Google => Err(AppError::Validation(
            "Google Translate provider is reserved but not implemented yet".to_string(),
        )),
        ConversationTranslationProvider::Apple => Err(AppError::Validation(
            "Apple Translate provider is reserved but not implemented yet".to_string(),
        )),
    }
}

/// Prompt optimization now dispatches against its **own** slot binding.
///
/// It used to reuse translation's `provider` / `cli` / `agent_id`; that implicit borrow is
/// exactly what #407 removes.
pub async fn optimize_prompt(
    port: Arc<dyn AgentExecutionPort>,
    binding: BoundSlotTarget,
    params: PromptOptimizationRequest,
) -> AppResult<PromptOptimizationResult> {
    validate_translation_prompt(&params.prompt)?;
    let ConversationTranslationProvider::Cli = params.provider else {
        return Err(AppError::Validation(
            "prompt optimization currently requires a CLI provider".to_string(),
        ));
    };
    let result = execute_agent_translation(
        port,
        binding,
        params.prompt,
        AgentExecutionPurpose::PromptOptimization,
        AgentExecutionLimits::default(),
    )
    .await?;
    Ok(PromptOptimizationResult {
        optimized_text: result.translated_text,
    })
}

async fn execute_agent_translation(
    port: Arc<dyn AgentExecutionPort>,
    binding: BoundSlotTarget,
    prompt: String,
    purpose: AgentExecutionPurpose,
    limits: AgentExecutionLimits,
) -> AppResult<ConversationTranslationResult> {
    validate_translation_prompt(&prompt)?;
    let (instance_id, model) = binding;
    // The bound instance is addressed by `provider_instance_id` only. `legacy_agent_id` stays
    // unset so the bridge has nothing to fall back to.
    let request = AgentExecutionRequest {
        execution_id: uuid::Uuid::new_v4().to_string(),
        target: AgentExecutionTarget::for_instance(instance_id).with_model(model),
        purpose,
        mode: AgentExecutionMode::OneShot,
        prompt: prompt.trim().to_string(),
        limits,
        recall_tools: None,
        cancellation: ExecutionCancellation::new(),
        observer: None,
    };
    request.validate().map_err(app_error_from_port)?;
    let result = port.execute(request).await.map_err(app_error_from_port)?;
    Ok(ConversationTranslationResult {
        translated_text: result.text,
    })
}

/// Lists the bound instance's models for one slot.
///
/// An unusable binding returns an explicit error rather than another instance's models.
pub fn list_bound_models(
    binding: Option<&BoundSlotTarget>,
    candidates: &[agent_contracts::AgentBindingCandidate],
    error: Option<String>,
) -> ConversationTranslationModelsResult {
    let Some((instance_id, _)) = binding else {
        return ConversationTranslationModelsResult {
            models: Vec::new(),
            error: error.or_else(|| Some("ai_binding_needs_repair".to_string())),
        };
    };
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(instance_id))
    else {
        return ConversationTranslationModelsResult {
            models: Vec::new(),
            error: Some("ai_binding_needs_repair: bound instance is gone".to_string()),
        };
    };
    ConversationTranslationModelsResult {
        // Already favourite-pinned and hidden-filtered by the control plane projection.
        models: candidate
            .models
            .iter()
            .map(|model| model.slug.clone())
            .collect(),
        error: None,
    }
}

pub fn app_error_from_port(error: AgentExecutionPortError) -> AppError {
    let view = error.to_view();
    match view.code.as_str() {
        "invalid_request" => AppError::Validation(view.message),
        "cancelled" => AppError::Cancelled(view.message),
        _ => AppError::Domain {
            code: view.code,
            message: view.message,
            retryable: view.retryable,
            details: None,
        },
    }
}

#[allow(dead_code)]
pub fn app_error_from_ai(error: AiExecutionError) -> AppError {
    let view = error.to_view();
    match view.code.as_str() {
        "invalid_request" => AppError::Validation(view.message),
        "cancelled" => AppError::Cancelled(view.message),
        _ => AppError::Domain {
            code: view.code,
            message: view.message,
            retryable: view.retryable,
            details: None,
        },
    }
}

#[allow(dead_code)]
pub fn parse_model_lines(bytes: &[u8]) -> Vec<String> {
    agent_engine::infrastructure::agent_execution::parse_model_descriptors_from_bytes(bytes)
        .into_iter()
        .map(|descriptor| descriptor.slug)
        .collect()
}
