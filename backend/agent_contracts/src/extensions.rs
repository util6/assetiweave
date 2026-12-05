use std::any::Any;

use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{envelope::OrderedEventEnvelope, provider::InteractionMode};

/// Extension point #1: instance directory layout policy (`T3Isolated` default; `NativePrimary` reserved).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageLayout {
    /// T3-compatible instance-isolated storage directories and credential stripping.
    #[default]
    T3Isolated,
    /// Future native-primary directory affinity mode.
    NativePrimary,
}

/// Optional host/MCP contextual note injected alongside a prompt.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct PromptContextNote {
    pub key: String,
    pub text: String,
}

/// Input to [`PromptPacker::pack`]. Keeps raw user input separate from handoff context.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct PromptPackInput {
    /// Unmodified raw user utterance (never polluted with handoff preamble).
    pub raw_user_input: String,
    /// Interaction mode for the turn.
    #[serde(default)]
    pub interaction_mode: InteractionMode,
    /// Optional deterministic Portable Handoff summary prepended before user input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff_context: Option<String>,
    /// Optional host/app context notes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app_context: Vec<PromptContextNote>,
}

/// Output produced by [`PromptPacker::pack`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct PackedPrompt {
    /// Final prompt payload sent to the provider driver.
    pub text: String,
    /// Byte/char prefix length belonging to synthetic inline context rather than `raw_user_input`.
    pub inline_context_len: usize,
    /// Clean user input preserved verbatim for UI projection and archive sedimentation.
    pub raw_user_input: String,
}

/// Extension point #2: single-method interface assembling provider prompt payloads from clean inputs.
pub trait PromptPacker: Send + Sync {
    /// Packs `raw_user_input`, `interaction_mode`, and optional `handoff_context` into a provider prompt.
    fn pack(&self, input: &PromptPackInput) -> PackedPrompt;
}

/// Default T3-compatible prompt packer preserving clean `raw_user_input` and `inline_context_len`.
#[derive(Clone, Copy, Debug, Default)]
pub struct T3CompatPacker;

impl PromptPacker for T3CompatPacker {
    fn pack(&self, input: &PromptPackInput) -> PackedPrompt {
        let mut prefix = String::new();
        if let Some(handoff) = input
            .handoff_context
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            prefix.push_str(handoff);
            prefix.push_str("\n\n");
        }
        for note in &input.app_context {
            let trimmed = note.text.trim();
            if !trimmed.is_empty() {
                prefix.push_str("[context:");
                prefix.push_str(note.key.trim());
                prefix.push_str("]\n");
                prefix.push_str(trimmed);
                prefix.push_str("\n\n");
            }
        }
        let inline_context_len = prefix.len();
        let mut text = prefix;
        text.push_str(&input.raw_user_input);
        PackedPrompt {
            text,
            inline_context_len,
            raw_user_input: input.raw_user_input.clone(),
        }
    }
}

/// Failure returned when an [`EventProjector`] cannot project a committed orchestration event.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize, Error)]
#[error("projection failed ({projector}): {message}")]
pub struct ProjectionError {
    pub projector: String,
    pub message: String,
}

impl ProjectionError {
    /// Constructs a new [`ProjectionError`].
    pub fn new(projector: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            projector: projector.into(),
            message: message.into(),
        }
    }
}

/// Type-erased mutable projection context passed to [`EventProjector::project`].
///
/// Downstream orchestrators implement this for their SQLite transaction wrapper without leaking
/// database dependencies into `agent_contracts`.
pub trait ProjectionContext: Any + Send {
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// Extension point #3: single-method interface projecting committed orchestration events into read models.
#[async_trait]
pub trait EventProjector: Send + Sync {
    /// Projects one committed [`OrderedEventEnvelope`] onto downstream read models or archive sinks.
    async fn project(
        &self,
        event: &OrderedEventEnvelope,
        ctx: &mut dyn ProjectionContext,
    ) -> Result<(), ProjectionError>;
}

#[cfg(test)]
#[path = "extensions_tests.rs"]
mod tests;
