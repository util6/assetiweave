//! `context.handoff` single-shot capability (ADR-0031 T06).
//!
//! Distills a conversation snapshot into a structured cross-tool handoff object
//! (`goal`, `keyDecisions`, `verifiedFindings`, `openQuestions`, `nextSteps`).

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

pub const CONTEXT_HANDOFF_CAPABILITY_ID: &str = "context.handoff";
const MAX_SNAPSHOT_CHARS: usize = 200_000;

const SYSTEM_GUIDANCE_V1: &str = "\
You produce crisp, factual cross-tool engineering handoff summaries.
Return ONLY a valid JSON object matching:
{\"goal\":\"...\",\"keyDecisions\":[\"...\"],\"verifiedFindings\":[\"...\"],\"openQuestions\":[\"...\"],\"nextSteps\":[\"...\"]}
IMMUTABLE CONTRACT:
1. goal must be a concise non-empty string.
2. Include only concrete facts supported by <session_snapshot>; never invent verification results.
3. Provide at least one non-empty item across keyDecisions, verifiedFindings, or nextSteps.
4. Keep the working language of the input unless <target_audience> explicitly requires another language.
5. Do not add commentary outside the JSON object.";

/// Input accepted by `context.handoff`.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextHandoffInput {
    #[serde(alias = "session_snapshot")]
    pub session_snapshot: String,
    #[serde(default, alias = "goal_hint")]
    pub goal_hint: Option<String>,
    #[serde(default, alias = "target_audience")]
    pub target_audience: Option<String>,
}

/// Output produced by `context.handoff`.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextHandoffOutput {
    pub goal: String,
    #[serde(default)]
    pub key_decisions: Vec<String>,
    #[serde(default)]
    pub verified_findings: Vec<String>,
    #[serde(default)]
    pub open_questions: Vec<String>,
    #[serde(default)]
    pub next_steps: Vec<String>,
}

#[derive(Clone, Debug)]
struct PreparedContextHandoff {
    session_snapshot: String,
    goal_hint: Option<String>,
    target_audience: Option<String>,
}

/// Registered `context.handoff` capability implementation.
pub struct ContextHandoffCapability {
    contract: CapabilityContract,
}

impl Default for ContextHandoffCapability {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextHandoffCapability {
    pub fn new() -> Self {
        let output_schema = serde_json::to_value(schemars::schema_for!(ContextHandoffOutput))
            .unwrap_or_else(|_| serde_json::json!({ "type": "object" }));
        Self {
            contract: CapabilityContract {
                id: CapabilityId::parse(CONTEXT_HANDOFF_CAPABILITY_ID)
                    .expect("static capability id"),
                display_name: "Context Handoff".to_string(),
                description:
                    "Synthesize a structured handoff summary (goal, decisions, findings, open questions, next steps) from a session snapshot."
                        .to_string(),
                default_slot: AiBusinessSlot::MemoryCognition,
                shape: ExecutionShape::SingleShotTransform,
                tools: Vec::new(),
                guidance_version: "v1".to_string(),
                output_contract: OutputContract::json_schema(
                    "context_handoff_output",
                    output_schema,
                ),
                max_repair_attempts: 1,
                requires_run_ledger: false,
            },
        }
    }

    pub async fn run(
        &self,
        ctx: &CapabilityExecContext,
        input: ContextHandoffInput,
    ) -> AppResult<ContextHandoffOutput> {
        let snapshot = input.session_snapshot.trim();
        if snapshot.is_empty() {
            return Err(AppError::Validation(
                "context.handoff sessionSnapshot is empty".to_string(),
            ));
        }
        if snapshot.chars().count() > MAX_SNAPSHOT_CHARS {
            return Err(AppError::Validation(
                "context.handoff sessionSnapshot is too large".to_string(),
            ));
        }
        let prepared = PreparedContextHandoff {
            session_snapshot: snapshot.to_string(),
            goal_hint: input
                .goal_hint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            target_audience: input
                .target_audience
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
        };
        let (output, _meta) = execute_single_shot(ctx, &self.runner(), &prepared).await?;
        Ok(output)
    }

    fn runner(&self) -> ContextHandoffRunner<'_> {
        ContextHandoffRunner {
            contract: &self.contract,
        }
    }
}

struct ContextHandoffRunner<'a> {
    contract: &'a CapabilityContract,
}

#[async_trait]
impl SingleShotCapability for ContextHandoffRunner<'_> {
    type Input = PreparedContextHandoff;
    type Output = ContextHandoffOutput;

    fn contract(&self) -> &CapabilityContract {
        self.contract
    }

    async fn prepare(
        &self,
        _ctx: &CapabilityExecContext,
        input: &Self::Input,
    ) -> AppResult<PreparedDispatch> {
        let mut user_prompt = String::new();
        if let Some(goal_hint) = &input.goal_hint {
            user_prompt.push_str("<goal_hint>\n");
            user_prompt.push_str(goal_hint);
            user_prompt.push_str("\n</goal_hint>\n\n");
        }
        if let Some(audience) = &input.target_audience {
            user_prompt.push_str("<target_audience>\n");
            user_prompt.push_str(audience);
            user_prompt.push_str("\n</target_audience>\n\n");
        }
        user_prompt.push_str("<session_snapshot>\n");
        user_prompt.push_str(&input.session_snapshot);
        user_prompt.push_str("\n</session_snapshot>");

        Ok(PreparedDispatch {
            system_instruction: Some(SYSTEM_GUIDANCE_V1.to_string()),
            user_prompt,
            response_format: Some(InferenceResponseFormat::JsonSchema {
                name: "context_handoff_output".to_string(),
                schema: serde_json::json!({
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["goal", "keyDecisions", "verifiedFindings", "openQuestions", "nextSteps"],
                    "properties": {
                        "goal": { "type": "string" },
                        "keyDecisions": { "type": "array", "items": { "type": "string" } },
                        "verifiedFindings": { "type": "array", "items": { "type": "string" } },
                        "openQuestions": { "type": "array", "items": { "type": "string" } },
                        "nextSteps": { "type": "array", "items": { "type": "string" } }
                    }
                }),
                strict: true,
            }),
            max_output_tokens: None,
            extra_env: Default::default(),
        })
    }

    fn verify(&self, _input: &Self::Input, raw_text: &str) -> VerificationOutcome<Self::Output> {
        let parsed = match parse_json_payload::<ContextHandoffOutput>(raw_text) {
            Ok(out) => out,
            Err(err) => {
                return VerificationOutcome::NeedsRepair {
                    diagnostics: vec![err],
                };
            }
        };
        let goal = parsed.goal.trim().to_string();
        let key_decisions = clean_items(parsed.key_decisions);
        let verified_findings = clean_items(parsed.verified_findings);
        let open_questions = clean_items(parsed.open_questions);
        let next_steps = clean_items(parsed.next_steps);

        let mut diagnostics = Vec::new();
        if goal.is_empty() {
            diagnostics.push("goal must not be empty".to_string());
        }
        if key_decisions.is_empty() && verified_findings.is_empty() && next_steps.is_empty() {
            diagnostics.push(
                "at least one of keyDecisions, verifiedFindings, or nextSteps must be non-empty"
                    .to_string(),
            );
        }
        if diagnostics.is_empty() {
            VerificationOutcome::Valid(ContextHandoffOutput {
                goal,
                key_decisions,
                verified_findings,
                open_questions,
                next_steps,
            })
        } else {
            VerificationOutcome::NeedsRepair { diagnostics }
        }
    }
}

#[async_trait]
impl RegisteredCapability for ContextHandoffCapability {
    fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(ContextHandoffInput))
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
        let typed: ContextHandoffInput = serde_json::from_value(input).map_err(|error| {
            AppError::Validation(format!("invalid context.handoff input: {error}"))
        })?;
        let output = self.run(ctx, typed).await?;
        serde_json::to_value(output).map_err(|error| {
            AppError::External(format!("serialize context.handoff output: {error}"))
        })
    }
}

fn clean_items(items: Vec<String>) -> Vec<String> {
    items
        .into_iter()
        .map(|item| item.trim().to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

#[cfg(test)]
#[path = "context_handoff_tests.rs"]
mod tests;
