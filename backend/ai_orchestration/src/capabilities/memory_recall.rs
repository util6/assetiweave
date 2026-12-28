//! `memory.recall` capability rewritten on the T08 dual-channel `aiwc` CLI engine (ADR-0031 T10).
//!
//! Zero host MCP glue: uses the same allowlisted read-only `aiwc` commands as `memory.cognition`,
//! followed by strict DB-backed reference existence verification within the session scope.

use agent_contracts::AiBusinessSlot;
use asset_core::contracts::{
    AppError, AppResult, CliCommandRule, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
};
use async_trait::async_trait;
use memory::{
    build_recall_prompt, MemoryRecallSession, MemoryRecallStructuredOutput, MemoryRecallTurn,
    MemoryScope,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{
    execute_exploration, parse_json_payload, CapabilityContract, CapabilityExecContext,
    ExplorationSpec, OutputContract, RegisteredCapability, VerificationOutcome,
};
use crate::types::{CapabilityId, ExecutionShape};

pub const MEMORY_RECALL_CAPABILITY_ID: &str = "memory.recall";
pub const MEMORY_RECALL_GUIDANCE_VERSION: &str = "memory.recall.v1";

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecallInput {
    pub query: String,
    #[serde(default)]
    pub scope: MemoryScope,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecallOutput {
    pub output: MemoryRecallStructuredOutput,
}

pub(crate) fn read_only_memory_recall_tools() -> Vec<CliCommandRule> {
    vec![
        CliCommandRule::read(&["conversation", "list"]),
        CliCommandRule::read(&["conversation", "outline"]),
        CliCommandRule::read(&["conversation", "card", "get"]),
        CliCommandRule::read(&["conversation", "block", "get"]),
        CliCommandRule::read(&["conversation", "search"]),
        CliCommandRule::read(&["memory", "state", "get"]),
        CliCommandRule::read(&["memory", "recent", "get"]),
        CliCommandRule::read(&["memory", "project", "get"]),
    ]
}

fn memory_recall_contract() -> CapabilityContract {
    CapabilityContract {
        id: CapabilityId::parse(MEMORY_RECALL_CAPABILITY_ID)
            .expect("valid memory.recall capability id"),
        display_name: "Memory Recall".to_string(),
        description: "Multi-turn deep recall powered by read-only aiwc CLI exploration and deterministic reference verification (zero MCP)".to_string(),
        shape: ExecutionShape::InteractiveSession,
        default_slot: AiBusinessSlot::MemoryRecall,
        tools: read_only_memory_recall_tools(),
        requires_run_ledger: false,
        output_contract: OutputContract::json_schema(
            "memory_recall_output",
            serde_json::to_value(schemars::schema_for!(MemoryRecallStructuredOutput))
                .unwrap_or_else(|_| serde_json::json!({ "type": "object" })),
        ),
        guidance_version: MEMORY_RECALL_GUIDANCE_VERSION.to_string(),
        max_repair_attempts: 1,
    }
}

/// Interactive deep-recall capability backed purely by T08 dual-channel `aiwc` exploration.
pub struct MemoryRecallCapability {
    contract: CapabilityContract,
}

impl Default for MemoryRecallCapability {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryRecallCapability {
    pub fn new() -> Self {
        Self {
            contract: memory_recall_contract(),
        }
    }

    pub fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    /// Executes one persistent Recall session turn and validates every reference against SQLite.
    pub async fn run_session_turn(
        &self,
        ctx: &CapabilityExecContext,
        session: &MemoryRecallSession,
        turn: &MemoryRecallTurn,
    ) -> AppResult<MemoryRecallStructuredOutput> {
        let prompt = build_recall_prompt(session, turn);
        let spec = ExplorationSpec::new(
            self.contract.id.clone(),
            self.contract.default_slot,
            Some("Return valid JSON with answer, sessionReferences, contentReferences, followUpSuggestions. Never fabricate IDs.".to_string()),
            prompt,
            self.contract.tools.clone(),
            DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
        );
        let exploration =
            execute_exploration(ctx, &self.contract, spec, verify_recall_shape).await?;
        // Async DB-backed truth check: every cited session/turn/block must exist inside `session.scope`.
        ctx.memory()
            .validate_memory_recall_output(&session.scope, &exploration.output)
            .await
    }
}

fn verify_recall_shape(raw_text: &str) -> VerificationOutcome<String> {
    let parsed = match parse_json_payload::<MemoryRecallStructuredOutput>(raw_text) {
        Ok(value) => value,
        Err(err) => {
            return VerificationOutcome::NeedsRepair {
                diagnostics: vec![format!("invalid MemoryRecallStructuredOutput JSON: {err}")],
            };
        }
    };
    if parsed.answer.trim().is_empty() {
        return VerificationOutcome::NeedsRepair {
            diagnostics: vec!["Recall answer must not be empty".to_string()],
        };
    }
    match serde_json::to_string(&parsed) {
        Ok(json) => VerificationOutcome::Valid(json),
        Err(err) => VerificationOutcome::NeedsRepair {
            diagnostics: vec![format!("failed to normalize recall JSON: {err}")],
        },
    }
}

#[async_trait]
impl RegisteredCapability for MemoryRecallCapability {
    fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(MemoryRecallInput))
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
        let parsed: MemoryRecallInput = serde_json::from_value(input)
            .map_err(|err| AppError::Validation(format!("invalid memory.recall input: {err}")))?;
        let now = chrono::Utc::now().to_rfc3339();
        let synthetic_session = MemoryRecallSession {
            id: format!("ephemeral-{}", uuid::Uuid::new_v4()),
            status: memory::MemoryRecallSessionStatus::Active,
            scope: parsed.scope,
            execution_context_key: "memory-recall:ephemeral".to_string(),
            agent_id: String::new(),
            model: None,
            turn_count: 1,
            active_turn_id: None,
            last_error: None,
            created_at: now.clone(),
            updated_at: now.clone(),
            turns: Vec::new(),
        };
        let synthetic_turn = MemoryRecallTurn {
            id: format!("turn-{}", uuid::Uuid::new_v4()),
            session_id: synthetic_session.id.clone(),
            sequence: 0,
            conversation_session_id: String::new(),
            conversation_turn_id: String::new(),
            status: memory::MemoryRecallTurnStatus::Running,
            user_text: parsed.query,
            structured_output: None,
            last_error: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let output = self
            .run_session_turn(ctx, &synthetic_session, &synthetic_turn)
            .await?;
        serde_json::to_value(MemoryRecallOutput { output })
            .map_err(|err| AppError::External(format!("failed to serialize recall output: {err}")))
    }
}

#[cfg(test)]
#[path = "memory_recall_tests.rs"]
mod tests;
