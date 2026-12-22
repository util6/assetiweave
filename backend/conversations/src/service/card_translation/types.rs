use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use asset_core::application::{AppError, AppResult};

#[derive(Debug, Serialize)]
#[allow(dead_code)]
pub struct ConversationTranslationAvailability {
    pub available: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

/// Availability of one AI business slot.
///
/// `agent_id` is the bound **instance** id; it is `null` whenever the binding needs repair,
/// because an unusable binding must never be reported as available.
#[derive(Debug, Serialize)]
pub struct ActionAvailability {
    pub available: bool,
    pub agent_id: Option<String>,
    pub installed: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConversationTranslationResult {
    pub translated_text: String,
}

/// A card-translation request.
///
/// The runtime instance and model come from the `translation.card` binding, never from the
/// request: that is what removes the old silent cross-instance fallback.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationTranslationRequest {
    pub provider: ConversationTranslationProvider,
    pub prompt: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PromptOptimizationRequest {
    pub provider: ConversationTranslationProvider,
    pub prompt: String,
}

#[derive(Debug, Serialize)]
pub struct PromptOptimizationResult {
    pub optimized_text: String,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationTranslationProvider {
    Cli,
    Google,
    Apple,
}

#[derive(Debug, Serialize)]
pub struct ConversationTranslationModelsResult {
    pub models: Vec<String>,
    pub error: Option<String>,
}

pub fn validate_translation_prompt(prompt: &str) -> AppResult<()> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err(AppError::Validation(
            "translation prompt is empty".to_string(),
        ));
    }
    if prompt.len() > 200_000 {
        return Err(AppError::Validation(
            "translation prompt is too large".to_string(),
        ));
    }
    Ok(())
}

/// Validates an explicitly pinned model id.
///
/// The binding owns model selection; this only guards against control characters and
/// absurd lengths so a corrupt stored value cannot reach the wire.
#[allow(dead_code)]
pub fn normalize_model(model: &str) -> AppResult<Option<String>> {
    let model = model.trim();
    if model.is_empty() {
        return Ok(None);
    }
    if model.len() > 120 || model.contains(['\n', '\r', '\0']) {
        return Err(AppError::Validation(
            "translation model is invalid".to_string(),
        ));
    }
    Ok(Some(model.to_string()))
}
