//! `conversation.topic_grouping` capability (F2 + mandatory Proposal Gate, ADR-0031 T11).
//!
//! Reads persisted `conversation_skill_invocations` traces and recent sessions read-only via
//! `ConversationsService`, verifies zero duplicate or fabricated session IDs, and writes a
//! `pending` gate into `capability_run_gates` instead of mutating user topic state directly.

use std::collections::HashSet;

use agent_contracts::AiBusinessSlot;
use asset_core::contracts::{AppError, AppResult};
use async_trait::async_trait;
use conversations::{ConversationSessionListParams, ConversationSkillInvocationOverviewParams};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::engine::{
    execute_single_shot, parse_json_payload, CapabilityContract, CapabilityExecContext,
    OutputContract, PreparedDispatch, RegisteredCapability, SingleShotCapability,
    VerificationOutcome,
};
use crate::runs::{
    create_run, create_run_gate, record_run_attempt, transition_run, GateStatus,
    NewRunAttemptInput, NewRunGateInput, NewRunInput, RunStatus, RunTriggerKind,
};
use crate::types::{CapabilityId, ExecutionShape};

pub const CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID: &str = "conversation.topic_grouping";
pub const CONVERSATION_TOPIC_GROUPING_GUIDANCE_VERSION: &str = "conversation.topic_grouping.v1";
pub const TOPIC_GROUPING_GATE_KIND: &str = "topic_grouping_proposal";

const SYSTEM_INSTRUCTION: &str = "\
You organize related conversations into coherent topic groups using the provided Skill invocation traces and session summaries.
Return strict JSON ONLY matching:
{
  \"groups\": [
    {
      \"topic_id\": \"<specific-kebab-case-id, NEVER 'general'>\",
      \"topic_name\": \"<concise human label>\",
      \"rationale\": \"<why these sessions belong together>\",
      \"session_ids\": [\"<exact candidate session_id>\"]
    }
  ]
}
Every session_id must appear in AT MOST one group and MUST come strictly from the candidate list.";

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicGroupingInput {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default, alias = "trigger_kind")]
    pub trigger_kind: Option<RunTriggerKind>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicGroupProposal {
    #[serde(alias = "topic_id")]
    pub topic_id: String,
    #[serde(alias = "topic_name")]
    pub topic_name: String,
    #[serde(default)]
    pub rationale: String,
    #[serde(alias = "session_ids")]
    pub session_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicGroupingOutput {
    pub run_id: String,
    pub gate_id: String,
    pub gate_status: GateStatus,
    pub groups: Vec<TopicGroupProposal>,
}

#[derive(Debug, Deserialize)]
struct ProposalEnvelope {
    #[serde(default)]
    groups: Vec<TopicGroupProposal>,
}

fn topic_grouping_contract() -> CapabilityContract {
    CapabilityContract {
        id: CapabilityId::parse(CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID)
            .expect("valid topic grouping capability id"),
        display_name: "Conversation Topic Grouping".to_string(),
        description: "Proposes conversation topic groups from persisted Skill invocation traces behind an idempotent approval gate".to_string(),
        shape: ExecutionShape::BoundedAgentic,
        default_slot: AiBusinessSlot::MemoryCognition,
        tools: Vec::new(),
        requires_run_ledger: true,
        output_contract: OutputContract::json_schema(
            "topic_grouping_proposal",
            serde_json::to_value(schemars::schema_for!(TopicGroupingOutput))
                .unwrap_or_else(|_| serde_json::json!({ "type": "object" })),
        ),
        guidance_version: CONVERSATION_TOPIC_GROUPING_GUIDANCE_VERSION.to_string(),
        max_repair_attempts: 1,
    }
}

pub(crate) fn verify_proposal_json(
    raw_text: &str,
    candidate_ids: &HashSet<String>,
) -> VerificationOutcome<Vec<TopicGroupProposal>> {
    let envelope = match parse_json_payload::<ProposalEnvelope>(raw_text) {
        Ok(parsed) => parsed,
        Err(err) => {
            return VerificationOutcome::NeedsRepair {
                diagnostics: vec![format!("invalid JSON output: {err}")],
            };
        }
    };
    if envelope.groups.is_empty() {
        return VerificationOutcome::NeedsRepair {
            diagnostics: vec!["groups must not be empty".to_string()],
        };
    }

    let mut diagnostics = Vec::new();
    let mut seen_sessions = HashSet::new();
    for (idx, group) in envelope.groups.iter().enumerate() {
        let tid = group.topic_id.trim();
        if tid.is_empty() || tid.eq_ignore_ascii_case("general") {
            diagnostics.push(format!(
                "groups[{idx}].topic_id '{tid}' is invalid (must be specific, never 'general')"
            ));
        }
        if group.topic_name.trim().is_empty() {
            diagnostics.push(format!("groups[{idx}].topic_name must not be empty"));
        }
        if group.session_ids.is_empty() {
            diagnostics.push(format!("groups[{idx}].session_ids must not be empty"));
        }
        for sid in &group.session_ids {
            let trimmed = sid.trim();
            if !candidate_ids.contains(trimmed) {
                diagnostics.push(format!(
                    "groups[{idx}].session_ids contains unknown session_id '{trimmed}'"
                ));
            } else if !seen_sessions.insert(trimmed.to_string()) {
                diagnostics.push(format!(
                    "duplicate session_id '{trimmed}' assigned to multiple groups"
                ));
            }
        }
    }

    if diagnostics.is_empty() {
        VerificationOutcome::Valid(envelope.groups)
    } else {
        VerificationOutcome::NeedsRepair { diagnostics }
    }
}

/// Proposal-gated topic grouping capability driven by persisted Skill invocation traces.
pub struct TopicGroupingCapability {
    contract: CapabilityContract,
}

impl Default for TopicGroupingCapability {
    fn default() -> Self {
        Self::new()
    }
}

impl TopicGroupingCapability {
    pub fn new() -> Self {
        Self {
            contract: topic_grouping_contract(),
        }
    }

    pub fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    pub async fn run(
        &self,
        ctx: &CapabilityExecContext,
        input: TopicGroupingInput,
    ) -> AppResult<TopicGroupingOutput> {
        let limit = input.limit.unwrap_or(50).clamp(1, 200);
        let sessions = ctx
            .conversations()
            .list_conversation_sessions(ConversationSessionListParams {
                adapter_id: None,
                source_id: None,
                query: None,
                limit: Some(limit),
                offset: None,
                project_path: None,
                since: None,
                until: None,
                window: None,
                range: None,
                parent_session_id: None,
                order_asc: false,
                model_tag_ids: None,
                skill_ids: None,
            })
            .await?;
        if sessions.is_empty() {
            return Err(AppError::Validation(
                "no sessions available for topic grouping".to_string(),
            ));
        }
        let overview = ctx
            .conversations()
            .list_conversation_skill_invocation_overview(
                ConversationSkillInvocationOverviewParams::default(),
            )
            .await?;

        let candidate_ids: HashSet<String> =
            sessions.iter().map(|s| s.session.id.clone()).collect();
        let mut clue_lines = Vec::new();
        clue_lines.push("Persisted Skill Invocation Traces:".to_string());
        if overview.skills.is_empty() {
            clue_lines.push("- (none recorded)".to_string());
        } else {
            for skill in overview.skills.iter().take(30) {
                clue_lines.push(format!(
                    "- skill={} slug={} sessions={} turns={}",
                    skill.skill_name, skill.slug, skill.session_count, skill.turn_count
                ));
            }
        }
        clue_lines.push("\nCandidate Sessions:".to_string());
        for item in &sessions {
            clue_lines.push(format!(
                "- session_id={} project={} title={}",
                item.session.id,
                item.session.project_path.as_deref().unwrap_or("(none)"),
                item.session.title
            ));
        }

        let pool = ctx.kernel().pool();
        let run = create_run(
            pool,
            &NewRunInput {
                id: None,
                capability_id: CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID,
                trigger_kind: input.trigger_kind.unwrap_or(RunTriggerKind::Manual),
                provider_instance_id: None,
                model_id: None,
                summary_json: serde_json::json!({
                    "candidateSessions": candidate_ids.len(),
                    "invokedSkills": overview.total_invoked_skills,
                }),
            },
        )
        .await?;
        let _ = transition_run(pool, &run.id, RunStatus::Running, None, None, None).await?;

        let runner = TopicGroupingRunner {
            contract: &self.contract,
            prompt: clue_lines.join("\n"),
            candidate_ids,
        };
        let dispatch = execute_single_shot(ctx, &runner, &()).await;

        let (groups, meta) = match dispatch {
            Ok(pair) => pair,
            Err(err) => {
                let code = err.code().to_string();
                let msg = err.to_string();
                let _ = transition_run(
                    pool,
                    &run.id,
                    RunStatus::Failed,
                    None,
                    Some(&code),
                    Some(&msg),
                )
                .await;
                return Err(err);
            }
        };

        let _ = record_run_attempt(
            pool,
            &NewRunAttemptInput {
                run_id: &run.id,
                task_id: None,
                attempt_no: 1,
                provider_instance_id: Some(meta.instance_id.as_str()),
                model_id: meta.requested_model.as_deref(),
                structured_output_mode: meta.structured_output_mode.map(|_| "prompt_json_fallback"),
                stop_reason: meta.stop_reason.map(|_| "stop"),
                repair_count: i64::from(meta.repair_attempts),
                elapsed_ms: Some(i64::try_from(meta.elapsed_ms).unwrap_or(i64::MAX)),
                usage_json: meta
                    .usage
                    .as_ref()
                    .and_then(|u| serde_json::to_value(u).ok()),
                error_code: None,
                error_message: None,
            },
        )
        .await?;

        let gate = create_run_gate(
            pool,
            &NewRunGateInput {
                run_id: &run.id,
                task_id: None,
                gate_kind: TOPIC_GROUPING_GATE_KIND,
                proposal_json: serde_json::json!({ "groups": groups }),
                idempotency_key: &format!("topic-grouping:{}", run.id),
            },
        )
        .await?;
        let _ = transition_run(
            pool,
            &run.id,
            RunStatus::AwaitingGate,
            Some(&serde_json::json!({
                "gateId": gate.id,
                "groupCount": groups.len(),
            })),
            None,
            None,
        )
        .await?;

        Ok(TopicGroupingOutput {
            run_id: run.id,
            gate_id: gate.id,
            gate_status: gate.status,
            groups,
        })
    }
}

struct TopicGroupingRunner<'a> {
    contract: &'a CapabilityContract,
    prompt: String,
    candidate_ids: HashSet<String>,
}

#[async_trait]
impl SingleShotCapability for TopicGroupingRunner<'_> {
    type Input = ();
    type Output = Vec<TopicGroupProposal>;

    fn contract(&self) -> &CapabilityContract {
        self.contract
    }

    async fn prepare(
        &self,
        _ctx: &CapabilityExecContext,
        _input: &Self::Input,
    ) -> AppResult<PreparedDispatch> {
        Ok(PreparedDispatch::plain(
            Some(SYSTEM_INSTRUCTION.to_string()),
            self.prompt.clone(),
        ))
    }

    fn verify(&self, _input: &Self::Input, raw_text: &str) -> VerificationOutcome<Self::Output> {
        verify_proposal_json(raw_text, &self.candidate_ids)
    }

    fn build_repair_prompt(&self, diagnostics: &[String]) -> String {
        format!(
            "Fix the validation errors below and return valid JSON only:\n- {}",
            diagnostics.join("\n- ")
        )
    }
}

#[async_trait]
impl RegisteredCapability for TopicGroupingCapability {
    fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(TopicGroupingInput))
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
        let parsed: TopicGroupingInput = serde_json::from_value(input).map_err(|err| {
            AppError::Validation(format!("invalid conversation.topic_grouping input: {err}"))
        })?;
        let output = self.run(ctx, parsed).await?;
        serde_json::to_value(output).map_err(|err| {
            AppError::External(format!("failed to serialize topic grouping output: {err}"))
        })
    }
}

#[cfg(test)]
#[path = "topic_grouping_tests.rs"]
mod tests;
