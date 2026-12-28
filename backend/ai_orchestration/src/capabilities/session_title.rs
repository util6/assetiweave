//! `session.title` single-shot capability (ADR-0031 T06).
//!
//! Generates a concise, readable single-line session title from the first prompt
//! and optional summary, enforcing deterministic length, newline, and quote checks
//! with bounded repair-once.

use agent_contracts::{AiBusinessSlot, InferenceResponseFormat};
use asset_core::contracts::{AppError, AppResult};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{
    execute_single_shot, parse_json_payload, CapabilityContract, CapabilityExecContext,
    OutputContract, PreparedDispatch, RegisteredCapability, SingleShotCapability,
    VerificationOutcome,
};
use crate::types::{CapabilityId, ExecutionShape};

pub const SESSION_TITLE_CAPABILITY_ID: &str = "session.title";
const MAX_FIRST_PROMPT_CHARS: usize = 100_000;
const DEFAULT_MAX_TITLE_CHARS: usize = 60;
const MIN_MAX_TITLE_CHARS: usize = 10;
const MAX_MAX_TITLE_CHARS: usize = 120;

const SYSTEM_GUIDANCE_V1: &str = "\
You write concise, informative conversation session titles.
Return ONLY a valid JSON object matching {\"title\":\"...\"}.
IMMUTABLE CONTRACT:
1. Return a single-line title (no newlines or carriage returns).
2. Do not wrap the title in surrounding quotes (\", ', 「, 」).
3. Keep the title in the same working language as the input.
4. Keep the title at or below the requested maximum character count.
5. Do not add explanations, labels, or markdown fences outside the JSON object.";

/// Input accepted by `session.title`.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionTitleInput {
    #[serde(alias = "first_prompt")]
    pub first_prompt: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default, alias = "max_chars")]
    pub max_chars: Option<usize>,
}

/// Output produced by `session.title`.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
pub struct SessionTitleOutput {
    pub title: String,
}

#[derive(Clone, Debug)]
struct PreparedSessionTitle {
    first_prompt: String,
    summary: Option<String>,
    max_chars: usize,
}

/// Registered `session.title` capability implementation.
pub struct SessionTitleCapability {
    contract: CapabilityContract,
}

impl Default for SessionTitleCapability {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionTitleCapability {
    pub fn new() -> Self {
        let output_schema = serde_json::to_value(schemars::schema_for!(SessionTitleOutput))
            .unwrap_or_else(|_| serde_json::json!({ "type": "object" }));
        Self {
            contract: CapabilityContract {
                id: CapabilityId::parse(SESSION_TITLE_CAPABILITY_ID)
                    .expect("static capability id"),
                display_name: "Session Title".to_string(),
                description:
                    "Generate a concise single-line session title from the first prompt and optional summary."
                        .to_string(),
                default_slot: AiBusinessSlot::PromptOptimization,
                shape: ExecutionShape::SingleShotTransform,
                tools: Vec::new(),
                guidance_version: "v1".to_string(),
                output_contract: OutputContract::json_schema("session_title_output", output_schema),
                max_repair_attempts: 1,
                requires_run_ledger: false,
            },
        }
    }

    pub async fn run(
        &self,
        ctx: &CapabilityExecContext,
        input: SessionTitleInput,
    ) -> AppResult<SessionTitleOutput> {
        let trimmed = input.first_prompt.trim();
        if trimmed.is_empty() {
            return Err(AppError::Validation(
                "session.title firstPrompt is empty".to_string(),
            ));
        }
        if trimmed.chars().count() > MAX_FIRST_PROMPT_CHARS {
            return Err(AppError::Validation(
                "session.title firstPrompt is too large".to_string(),
            ));
        }
        let max_chars = input
            .max_chars
            .unwrap_or(DEFAULT_MAX_TITLE_CHARS)
            .clamp(MIN_MAX_TITLE_CHARS, MAX_MAX_TITLE_CHARS);
        let prepared = PreparedSessionTitle {
            first_prompt: trimmed.to_string(),
            summary: input
                .summary
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            max_chars,
        };
        let (output, _meta) = execute_single_shot(ctx, &self.runner(), &prepared).await?;
        Ok(output)
    }

    fn runner(&self) -> SessionTitleRunner<'_> {
        SessionTitleRunner {
            contract: &self.contract,
        }
    }
}

struct SessionTitleRunner<'a> {
    contract: &'a CapabilityContract,
}

#[async_trait]
impl SingleShotCapability for SessionTitleRunner<'_> {
    type Input = PreparedSessionTitle;
    type Output = SessionTitleOutput;

    fn contract(&self) -> &CapabilityContract {
        self.contract
    }

    async fn prepare(
        &self,
        _ctx: &CapabilityExecContext,
        input: &Self::Input,
    ) -> AppResult<PreparedDispatch> {
        let mut user_prompt = format!(
            "max_chars: {}\n\n<first_prompt>\n{}\n</first_prompt>",
            input.max_chars, input.first_prompt
        );
        if let Some(summary) = &input.summary {
            user_prompt.push_str("\n\n<summary>\n");
            user_prompt.push_str(summary);
            user_prompt.push_str("\n</summary>");
        }
        Ok(PreparedDispatch {
            system_instruction: Some(SYSTEM_GUIDANCE_V1.to_string()),
            user_prompt,
            response_format: Some(InferenceResponseFormat::JsonSchema {
                name: "session_title_output".to_string(),
                schema: serde_json::json!({
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title"],
                    "properties": {
                        "title": { "type": "string" }
                    }
                }),
                strict: true,
            }),
            max_output_tokens: None,
            extra_env: Default::default(),
        })
    }

    fn verify(&self, input: &Self::Input, raw_text: &str) -> VerificationOutcome<Self::Output> {
        let parsed = match parse_json_payload::<SessionTitleOutput>(raw_text) {
            Ok(out) => out,
            Err(err) => {
                return VerificationOutcome::NeedsRepair {
                    diagnostics: vec![err],
                };
            }
        };
        let title = parsed.title.trim();
        let mut diagnostics = Vec::new();
        if title.is_empty() {
            diagnostics.push("title must not be empty".to_string());
        }
        if title.contains('\n') || title.contains('\r') {
            diagnostics.push("title must be a single line without newlines".to_string());
        }
        if has_surrounding_quotes(title) {
            diagnostics.push("title must not be wrapped in surrounding quotes".to_string());
        }
        let len = title.chars().count();
        if len > input.max_chars {
            diagnostics.push(format!(
                "title exceeds max_chars ({len} > {})",
                input.max_chars
            ));
        }
        if diagnostics.is_empty() {
            VerificationOutcome::Valid(SessionTitleOutput {
                title: title.to_string(),
            })
        } else {
            VerificationOutcome::NeedsRepair { diagnostics }
        }
    }
}

#[async_trait]
impl RegisteredCapability for SessionTitleCapability {
    fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(SessionTitleInput))
            .unwrap_or_else(|_| serde_json::json!({ "type": "object" }))
    }

    fn output_schema(&self) -> serde_json::Value {
        self.contract.output_contract.json_schema.clone()
    }

    async fn run_json(
        &self,
        ctx: &CapabilityExecContext,
        input: serde_json::Value,
    ) -> AppResult<serde_json::Value> {
        let typed: SessionTitleInput = serde_json::from_value(input).map_err(|error| {
            AppError::Validation(format!("invalid session.title input: {error}"))
        })?;
        let output = self.run(ctx, typed).await?;
        serde_json::to_value(output)
            .map_err(|error| AppError::External(format!("serialize session.title output: {error}")))
    }
}

fn has_surrounding_quotes(text: &str) -> bool {
    (text.starts_with('"') && text.ends_with('"') && text.len() >= 2)
        || (text.starts_with('\'') && text.ends_with('\'') && text.len() >= 2)
        || (text.starts_with('「') && text.ends_with('」'))
}

#[cfg(test)]
#[path = "session_title_tests.rs"]
mod tests;
