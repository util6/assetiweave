//! Stateless structured inference contracts for the M-to-N capability bus.
//!
//! These types model pure request/response and streaming inference with zero `cwd`,
//! subprocess, or thread-lifecycle concepts. Message content parts and tool definitions
//! are modeled explicitly so a future in-app mini-agent loop can layer directly on top
//! of `ProviderAdapter::run_inference_stream` without breaking the wire contracts.

use std::{fmt, pin::Pin};

use futures_core::Stream;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    error::ProviderError, events::TurnUsage, provider::ProviderInstanceConfig,
    ExecutionCancellation,
};

/// Wire API dialect spoken by a Direct HTTP API instance (OpenAI family first).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Deserialize,
    Eq,
    Hash,
    JsonSchema,
    Ord,
    PartialEq,
    PartialOrd,
    Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum InferenceWireApi {
    /// OpenAI Chat Completions API (`POST {base_url}/chat/completions`).
    #[default]
    #[serde(
        rename = "openai_chat",
        alias = "openai_chat_completions",
        alias = "chat_completions"
    )]
    OpenAiChatCompletions,
    /// OpenAI Responses API (`POST {base_url}/responses`).
    #[serde(rename = "openai_responses", alias = "responses")]
    OpenAiResponses,
}

impl InferenceWireApi {
    /// Stable wire identifier persisted inside `driver_config.wireApi`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenAiChatCompletions => "openai_chat",
            Self::OpenAiResponses => "openai_responses",
        }
    }

    /// Parses a wire API dialect string.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "openai_chat" | "openai-chat" | "openai_chat_completions" | "chat_completions" => {
                Some(Self::OpenAiChatCompletions)
            }
            "openai_responses" | "openai-responses" | "responses" => Some(Self::OpenAiResponses),
            _ => None,
        }
    }
}

/// Role attached to one [`InferenceMessage`].
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Structured tool invocation emitted by an assistant turn (reserved mini-agent seam).
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InferenceToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON string holding tool arguments as emitted by the model.
    pub arguments_json: String,
}

/// One typed content part inside an [`InferenceMessage`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InferenceContentPart {
    Text {
        text: String,
    },
    ToolCall(InferenceToolCall),
    ToolResult {
        tool_call_id: String,
        content: String,
        #[serde(default)]
        is_error: bool,
    },
}

/// One message in a multi-turn stateless inference request.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InferenceMessage {
    pub role: InferenceRole,
    pub content: Vec<InferenceContentPart>,
}

impl InferenceMessage {
    /// Builds a single-part text message with `role`.
    pub fn text(role: InferenceRole, text: impl Into<String>) -> Self {
        Self {
            role,
            content: vec![InferenceContentPart::Text { text: text.into() }],
        }
    }

    /// Builds a system text message.
    pub fn system_text(text: impl Into<String>) -> Self {
        Self::text(InferenceRole::System, text)
    }

    /// Builds a user text message.
    pub fn user_text(text: impl Into<String>) -> Self {
        Self::text(InferenceRole::User, text)
    }

    /// Builds an assistant text message.
    pub fn assistant_text(text: impl Into<String>) -> Self {
        Self::text(InferenceRole::Assistant, text)
    }
}

/// Function/tool declaration forwarded to inference endpoints (reserved mini-agent seam).
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InferenceToolDefinition {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub parameters_schema: serde_json::Value,
}

/// Optional structured-output constraint for inference responses.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InferenceResponseFormat {
    Text,
    JsonObject,
    JsonSchema {
        name: String,
        schema: serde_json::Value,
        #[serde(default)]
        strict: bool,
    },
}

/// Normalized stop reason for an inference response.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InferenceStopReason {
    #[default]
    Stop,
    Length,
    ToolCalls,
    ContentFilter,
    Other,
}

/// Pure structured input payload shared between [`InferenceRequest`] and [`crate::execution_port::AgentExecutionRequest`].
#[derive(Clone, Default, PartialEq)]
pub struct InferenceInput {
    pub system_instruction: Option<String>,
    pub messages: Vec<InferenceMessage>,
    pub tools: Vec<InferenceToolDefinition>,
    pub response_format: Option<InferenceResponseFormat>,
    pub max_output_tokens: Option<u32>,
    /// Defaults to `None` so reasoning models that reject `temperature` are not broken.
    pub temperature: Option<f32>,
}

impl InferenceInput {
    /// Builds a single user-text input payload with `temperature = None`.
    pub fn user_text(text: impl Into<String>) -> Self {
        Self {
            messages: vec![InferenceMessage::user_text(text)],
            ..Self::default()
        }
    }

    /// Builds a system-instruction + user-text input payload with `temperature = None`.
    pub fn with_system_and_user(system: impl Into<String>, user: impl Into<String>) -> Self {
        Self {
            system_instruction: Some(system.into()),
            messages: vec![InferenceMessage::user_text(user)],
            ..Self::default()
        }
    }
}

impl fmt::Debug for InferenceInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InferenceInput")
            .field("has_system_instruction", &self.system_instruction.is_some())
            .field("message_count", &self.messages.len())
            .field("tool_count", &self.tools.len())
            .field("response_format", &self.response_format)
            .field("max_output_tokens", &self.max_output_tokens)
            .field("temperature", &self.temperature)
            .finish()
    }
}

/// Wire negotiation mode used to obtain structured output for an execution.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StructuredOutputMode {
    #[default]
    PlainText,
    PromptJsonFallback,
    NativeJsonObject,
    NativeJsonSchema,
}

/// Input parameters for [`crate::adapter::ProviderAdapter::run_inference`] and
/// [`crate::adapter::ProviderAdapter::run_inference_stream`].
#[derive(Clone)]
pub struct InferenceRequest {
    pub instance_config: ProviderInstanceConfig,
    pub model: String,
    pub input: InferenceInput,
    pub timeout_ms: u64,
    pub cancellation: ExecutionCancellation,
}

impl fmt::Debug for InferenceRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InferenceRequest")
            .field("instance_id", &self.instance_config.instance_id)
            .field("driver", &self.instance_config.driver)
            .field("model", &self.model)
            .field(
                "has_system_instruction",
                &self.input.system_instruction.is_some(),
            )
            .field("message_count", &self.input.messages.len())
            .field("tool_count", &self.input.tools.len())
            .field("response_format", &self.input.response_format)
            .field("max_output_tokens", &self.input.max_output_tokens)
            .field("temperature", &self.input.temperature)
            .field("timeout_ms", &self.timeout_ms)
            .field("cancellation", &self.cancellation)
            .finish()
    }
}

/// Final normalized output of a stateless inference call.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InferenceResponse {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<InferenceToolCall>,
    #[serde(default)]
    pub stop_reason: InferenceStopReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TurnUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
}

/// Streaming event emitted during stateless inference.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InferenceEvent {
    TextDelta { text: String },
    ReasoningDelta { text: String },
    Completed(InferenceResponse),
}

/// Async stream of [`InferenceEvent`] frames.
pub type InferenceEventStream =
    Pin<Box<dyn Stream<Item = Result<InferenceEvent, ProviderError>> + Send>>;

#[cfg(test)]
#[path = "inference_tests.rs"]
mod tests;
