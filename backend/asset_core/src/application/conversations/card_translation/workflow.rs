use std::sync::Arc;

use agent_contracts::{
    AgentExecutionLimits, AgentExecutionMode, AgentExecutionPort, AgentExecutionPortError,
    AgentExecutionPurpose, AgentExecutionRequest, AgentExecutionTarget, ExecutionCancellation,
};

use crate::backend::{
    application::{agents::resolve_agent_for, AppError, AppResult},
    domain::agents::{ActionId, AgentId},
    infrastructure::agent_execution::AiExecutionError,
};

use super::types::{
    normalize_model, validate_translation_prompt, ActionAvailability, ConversationTranslationCli,
    ConversationTranslationConnectionRequest, ConversationTranslationModelsRequest,
    ConversationTranslationModelsResult, ConversationTranslationProvider,
    ConversationTranslationRequest, OpencodeTranslationAvailability, OpencodeTranslationRequest,
    OpencodeTranslationResult, PromptOptimizationRequest, PromptOptimizationResult,
};

pub fn check_action_availability_with_settings(
    port: &dyn AgentExecutionPort,
    action: &ActionId,
    settings: &serde_json::Value,
) -> ActionAvailability {
    let Ok((agent_id, _model)) = resolve_agent_for(action, settings) else {
        return ActionAvailability {
            available: false,
            agent_id: None,
            installed: false,
            version: None,
            error: Some(format!(
                "unknown or unavailable action: {}",
                action.as_str()
            )),
        };
    };
    let target = AgentExecutionTarget::for_legacy_agent(agent_id.as_str());
    let availability = port.check_availability_cached(&target);
    ActionAvailability {
        available: availability.available,
        agent_id: Some(agent_id.to_string()),
        installed: availability.installed,
        version: availability.version,
        error: availability.error,
    }
}

pub fn check_opencode_translation_availability_with_settings(
    port: &dyn AgentExecutionPort,
    settings: &serde_json::Value,
) -> OpencodeTranslationAvailability {
    let availability =
        check_action_availability_with_settings(port, &ActionId::new("translation.card"), settings);
    OpencodeTranslationAvailability {
        available: availability.available,
        version: availability.version,
        error: availability.error,
    }
}

pub fn check_prompt_optimization_availability_with_settings(
    port: &dyn AgentExecutionPort,
    settings: &serde_json::Value,
) -> ActionAvailability {
    check_action_availability_with_settings(port, &ActionId::new("prompt.optimization"), settings)
}

pub async fn test_conversation_translation_connection(
    port: Arc<dyn AgentExecutionPort>,
    params: ConversationTranslationConnectionRequest,
) -> OpencodeTranslationAvailability {
    let result = match params.provider {
        ConversationTranslationProvider::Cli => {
            let model = normalize_model(&params.model);
            match model {
                Ok(model) => {
                    if let Some(agent_id) = params.agent_id.as_deref() {
                        let id = match resolve_agent_id(Some(agent_id), params.cli) {
                            Ok(id) => id,
                            Err(e) => {
                                return OpencodeTranslationAvailability {
                                    available: false,
                                    version: None,
                                    error: Some(e.to_string()),
                                }
                            }
                        };
                        execute_agent_translation(
                            port,
                            id,
                            params.prompt,
                            model,
                            AgentExecutionPurpose::ConnectionTest,
                            connection_test_limits(),
                        )
                        .await
                    } else {
                        match params.cli {
                            ConversationTranslationCli::Opencode => {
                                execute_opencode_translation(
                                    port,
                                    params.prompt,
                                    model,
                                    AgentExecutionPurpose::ConnectionTest,
                                    connection_test_limits(),
                                )
                                .await
                            }
                            cli => {
                                let id = match resolve_agent_id(None, cli) {
                                    Ok(id) => id,
                                    Err(e) => {
                                        return OpencodeTranslationAvailability {
                                            available: false,
                                            version: None,
                                            error: Some(e.to_string()),
                                        }
                                    }
                                };
                                execute_agent_translation(
                                    port,
                                    id,
                                    params.prompt,
                                    model,
                                    AgentExecutionPurpose::ConnectionTest,
                                    connection_test_limits(),
                                )
                                .await
                            }
                        }
                    }
                }
                Err(e) => Err(e),
            }
        }
        provider => {
            translate_conversation_card(
                port,
                ConversationTranslationRequest {
                    provider,
                    agent_id: params.agent_id,
                    cli: params.cli,
                    model: params.model,
                    prompt: params.prompt,
                },
            )
            .await
        }
    };

    match result {
        Ok(_) => OpencodeTranslationAvailability {
            available: true,
            version: None,
            error: None,
        },
        Err(error) => OpencodeTranslationAvailability {
            available: false,
            version: None,
            error: Some(error.to_string()),
        },
    }
}

pub fn list_conversation_translation_models(
    port: &dyn AgentExecutionPort,
    params: ConversationTranslationModelsRequest,
) -> ConversationTranslationModelsResult {
    let ConversationTranslationProvider::Cli = params.provider else {
        return ConversationTranslationModelsResult {
            models: Vec::new(),
            error: Some(
                "model listing is only available for CLI translation providers".to_string(),
            ),
        };
    };

    match params.cli {
        ConversationTranslationCli::Opencode => {
            let target = AgentExecutionTarget::for_legacy_agent("opencode");
            match port.discover_models_cached(&target) {
                Ok(models) => ConversationTranslationModelsResult {
                    models: models.into_iter().map(|m| m.slug).collect(),
                    error: None,
                },
                Err(error) => ConversationTranslationModelsResult {
                    models: Vec::new(),
                    error: Some(error.to_string()),
                },
            }
        }
        ConversationTranslationCli::Gemini => ConversationTranslationModelsResult {
            models: Vec::new(),
            error: Some(
                "Gemini CLI does not expose a model listing command; enter a model manually"
                    .to_string(),
            ),
        },
    }
}

pub async fn translate_conversation_card(
    port: Arc<dyn AgentExecutionPort>,
    params: ConversationTranslationRequest,
) -> AppResult<OpencodeTranslationResult> {
    validate_translation_prompt(&params.prompt)?;
    let model = normalize_model(&params.model)?;

    match params.provider {
        ConversationTranslationProvider::Cli => {
            if let Some(agent_id) = params.agent_id.as_deref() {
                execute_agent_translation(
                    port,
                    resolve_agent_id(Some(agent_id), params.cli)?,
                    params.prompt,
                    model,
                    AgentExecutionPurpose::Translation,
                    AgentExecutionLimits::default(),
                )
                .await
            } else {
                translate_with_cli(port, params.cli, model, params.prompt).await
            }
        }
        ConversationTranslationProvider::Google => Err(AppError::Validation(
            "Google Translate provider is reserved but not implemented yet".to_string(),
        )),
        ConversationTranslationProvider::Apple => Err(AppError::Validation(
            "Apple Translate provider is reserved but not implemented yet".to_string(),
        )),
    }
}

pub async fn optimize_prompt(
    port: Arc<dyn AgentExecutionPort>,
    params: PromptOptimizationRequest,
) -> AppResult<PromptOptimizationResult> {
    validate_translation_prompt(&params.prompt)?;
    let model = normalize_model(&params.model)?;
    let ConversationTranslationProvider::Cli = params.provider else {
        return Err(AppError::Validation(
            "prompt optimization currently requires a CLI provider".to_string(),
        ));
    };
    let result = execute_agent_translation(
        port,
        resolve_agent_id(params.agent_id.as_deref(), params.cli)?,
        params.prompt,
        model,
        AgentExecutionPurpose::PromptOptimization,
        AgentExecutionLimits::default(),
    )
    .await?;
    Ok(PromptOptimizationResult {
        optimized_text: result.translated_text,
    })
}

pub fn prepare_opencode_agent_translation(
    params: ConversationTranslationRequest,
) -> AppResult<(AgentId, String, Option<String>)> {
    let ConversationTranslationProvider::Cli = params.provider else {
        return Err(AppError::Validation(
            "AI execution tasks require a CLI translation provider".to_string(),
        ));
    };
    validate_translation_prompt(&params.prompt)?;
    let model = normalize_model(&params.model)?;
    let agent_id = resolve_agent_id(params.agent_id.as_deref(), params.cli)?;
    Ok((agent_id, params.prompt.trim().to_string(), model))
}

pub async fn translate_conversation_card_with_opencode(
    port: Arc<dyn AgentExecutionPort>,
    params: OpencodeTranslationRequest,
) -> AppResult<OpencodeTranslationResult> {
    validate_translation_prompt(&params.prompt)?;
    execute_opencode_translation(
        port,
        params.prompt,
        None,
        AgentExecutionPurpose::Translation,
        AgentExecutionLimits::default(),
    )
    .await
}

async fn translate_with_cli(
    port: Arc<dyn AgentExecutionPort>,
    cli: ConversationTranslationCli,
    model: Option<String>,
    prompt: String,
) -> AppResult<OpencodeTranslationResult> {
    match cli {
        ConversationTranslationCli::Opencode => {
            execute_opencode_translation(
                port,
                prompt,
                model,
                AgentExecutionPurpose::Translation,
                AgentExecutionLimits::default(),
            )
            .await
        }
        cli => {
            execute_agent_translation(
                port,
                resolve_agent_id(None, cli)?,
                prompt,
                model,
                AgentExecutionPurpose::Translation,
                AgentExecutionLimits::default(),
            )
            .await
        }
    }
}

fn resolve_agent_id(agent_id: Option<&str>, cli: ConversationTranslationCli) -> AppResult<AgentId> {
    if let Some(agent_id) = agent_id.map(str::trim).filter(|value| !value.is_empty()) {
        return AgentId::parse(agent_id).map_err(|error| AppError::Validation(error.to_string()));
    }
    let legacy_id = match cli {
        ConversationTranslationCli::Opencode => "opencode",
        ConversationTranslationCli::Gemini => "gemini",
    };
    AgentId::parse(legacy_id).map_err(|error| AppError::Validation(error.to_string()))
}

async fn execute_agent_translation(
    port: Arc<dyn AgentExecutionPort>,
    agent_id: AgentId,
    prompt: String,
    model: Option<String>,
    purpose: AgentExecutionPurpose,
    limits: AgentExecutionLimits,
) -> AppResult<OpencodeTranslationResult> {
    validate_translation_prompt(&prompt)?;
    let request = AgentExecutionRequest {
        execution_id: uuid::Uuid::new_v4().to_string(),
        target: AgentExecutionTarget::for_legacy_agent(agent_id.as_str()).with_model(model),
        purpose,
        mode: AgentExecutionMode::OneShot,
        prompt: prompt.trim().to_string(),
        tenant_id: None,
        limits,
        recall_tools: None,
        cancellation: ExecutionCancellation::new(),
        observer: None,
    };
    request.validate().map_err(app_error_from_port)?;
    let result = port.execute(request).await.map_err(app_error_from_port)?;
    Ok(OpencodeTranslationResult {
        translated_text: result.text,
    })
}

async fn execute_opencode_translation(
    port: Arc<dyn AgentExecutionPort>,
    prompt: String,
    model: Option<String>,
    purpose: AgentExecutionPurpose,
    limits: AgentExecutionLimits,
) -> AppResult<OpencodeTranslationResult> {
    validate_translation_prompt(&prompt)?;
    let prompt = prompt.trim().to_string();
    execute_agent_translation(port, opencode_agent_id(), prompt, model, purpose, limits).await
}

fn opencode_agent_id() -> AgentId {
    AgentId::parse("opencode").expect("builtin OpenCode agent id must be valid")
}

fn connection_test_limits() -> AgentExecutionLimits {
    AgentExecutionLimits {
        total_timeout_ms: 30_000,
        ..AgentExecutionLimits::default()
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

pub fn parse_model_lines(bytes: &[u8]) -> Vec<String> {
    crate::backend::infrastructure::agent_execution::parse_model_descriptors_from_bytes(bytes)
        .into_iter()
        .map(|descriptor| descriptor.slug)
        .collect()
}
