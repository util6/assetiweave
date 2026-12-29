//! Bounded-agentic `memory.cognition` capability built on T08 dual-channel exploration (ADR-0031 T09).

mod commit;
mod prepare;
mod presync;
mod verify;

pub use presync::{run_memory_presync, MemoryPresyncOutcome};

use std::collections::BTreeMap;

use agent_contracts::AiBusinessSlot;
use asset_core::contracts::{AppError, AppResult, DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::capabilities::{read_only_memory_tools, stop_reason_str, structured_output_mode_str};
use crate::engine::{
    execute_exploration, resolve_capability_binding, CapabilityContract, CapabilityExecContext,
    ExplorationSpec, OutputContract, RegisteredCapability,
};
use crate::runs::{
    create_run, create_run_task, record_run_attempt, transition_run, transition_run_task,
    NewRunAttemptInput, NewRunInput, NewRunTaskInput, RunStatus, RunTaskStatus, RunTriggerKind,
};
use crate::types::{CapabilityId, ExecutionShape};

pub const MEMORY_COGNITION_CAPABILITY_ID: &str = "memory.cognition";
pub const MEMORY_COGNITION_GUIDANCE_VERSION: &str = "memory.cognition.v1";
const DEFAULT_MAX_SESSIONS_PER_BATCH: usize = 5;

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionInput {
    #[serde(default, alias = "project_slug")]
    pub project_slug: Option<String>,
    #[serde(default, alias = "max_sessions_per_batch")]
    pub max_sessions_per_batch: Option<usize>,
    #[serde(default, alias = "dry_run")]
    pub dry_run: bool,
    #[serde(default, alias = "trigger_kind")]
    pub trigger_kind: Option<RunTriggerKind>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionBatchPreview {
    pub batch_key: String,
    pub project_slug: String,
    pub session_ids: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryCognitionOutput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub dry_run: bool,
    pub projects_scanned: usize,
    pub sessions_discovered: usize,
    pub batches_planned: usize,
    pub batches_succeeded: usize,
    pub batches_failed: usize,
    pub batches_cancelled: usize,
    pub commits_applied: usize,
    pub watermarks_advanced: usize,
    pub previews: Vec<MemoryCognitionBatchPreview>,
}

fn memory_cognition_contract() -> CapabilityContract {
    CapabilityContract {
        id: CapabilityId::parse(MEMORY_COGNITION_CAPABILITY_ID)
            .expect("valid memory.cognition capability id"),
        display_name: "Memory Cognition".to_string(),
        description: "Incrementally distills unprocessed conversations into project topic trees with L1->L2/L3 read-only drill-down and strict batch verification".to_string(),
        shape: ExecutionShape::BoundedAgentic,
        default_slot: AiBusinessSlot::MemoryCognition,
        tools: read_only_memory_tools(),
        requires_run_ledger: true,
        output_contract: OutputContract::json_schema(
            "memory_cognition_output",
            serde_json::to_value(schemars::schema_for!(MemoryCognitionOutput))
                .unwrap_or_else(|_| serde_json::json!({ "type": "object" })),
        ),
        guidance_version: MEMORY_COGNITION_GUIDANCE_VERSION.to_string(),
        max_repair_attempts: 1,
    }
}

/// Bounded-agentic capability replacing the legacy `memory/src/workflows/*` pipelines.
pub struct MemoryCognitionCapability {
    contract: CapabilityContract,
}

impl Default for MemoryCognitionCapability {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryCognitionCapability {
    pub fn new() -> Self {
        Self {
            contract: memory_cognition_contract(),
        }
    }

    pub fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    pub async fn run(
        &self,
        ctx: &CapabilityExecContext,
        input: MemoryCognitionInput,
    ) -> AppResult<MemoryCognitionOutput> {
        let batches = prepare::plan_batches(ctx, &input).await?;
        self.run_with_batches(ctx, input, batches).await
    }

    pub(crate) async fn plan_batches_for_pipeline(
        &self,
        ctx: &CapabilityExecContext,
        input: &MemoryCognitionInput,
    ) -> AppResult<Vec<prepare::PlannedBatch>> {
        prepare::plan_batches(ctx, input).await
    }

    pub(crate) async fn run_with_batches(
        &self,
        ctx: &CapabilityExecContext,
        input: MemoryCognitionInput,
        batches: Vec<prepare::PlannedBatch>,
    ) -> AppResult<MemoryCognitionOutput> {
        let projects_scanned = batches
            .iter()
            .map(|b| b.project_slug.as_str())
            .collect::<std::collections::HashSet<_>>()
            .len();
        let sessions_discovered: usize = batches.iter().map(|b| b.sessions.len()).sum();
        let previews: Vec<MemoryCognitionBatchPreview> = batches
            .iter()
            .map(|b| MemoryCognitionBatchPreview {
                batch_key: b.batch_key.clone(),
                project_slug: b.project_slug.clone(),
                session_ids: b.sessions.iter().map(|s| s.session_id.clone()).collect(),
            })
            .collect();

        if input.dry_run {
            return Ok(MemoryCognitionOutput {
                run_id: None,
                dry_run: true,
                projects_scanned,
                sessions_discovered,
                batches_planned: batches.len(),
                batches_succeeded: 0,
                batches_failed: 0,
                batches_cancelled: 0,
                commits_applied: 0,
                watermarks_advanced: 0,
                previews,
            });
        }

        if batches.is_empty() {
            return Ok(MemoryCognitionOutput {
                run_id: None,
                dry_run: false,
                projects_scanned: 0,
                sessions_discovered: 0,
                batches_planned: 0,
                batches_succeeded: 0,
                batches_failed: 0,
                batches_cancelled: 0,
                commits_applied: 0,
                watermarks_advanced: 0,
                previews: Vec::new(),
            });
        }

        let pool = ctx.kernel().pool();
        let run = create_run(
            pool,
            &NewRunInput {
                id: None,
                capability_id: MEMORY_COGNITION_CAPABILITY_ID,
                trigger_kind: input.trigger_kind.unwrap_or(RunTriggerKind::Manual),
                provider_instance_id: None,
                model_id: None,
                summary_json: serde_json::json!({
                    "projects": projects_scanned,
                    "sessions": sessions_discovered,
                    "batches": batches.len(),
                }),
            },
        )
        .await?;
        let _ = transition_run(pool, &run.id, RunStatus::Running, None, None, None).await?;

        let mut task_ids: BTreeMap<String, String> = BTreeMap::new();
        for batch in &batches {
            let task = create_run_task(
                pool,
                &NewRunTaskInput {
                    id: None,
                    run_id: &run.id,
                    task_key: &batch.batch_key,
                    ordinal: batch.ordinal as i64,
                    cursor_json: None,
                    payload_json: serde_json::json!({
                        "projectSlug": batch.project_slug,
                        "sessionIds": batch.sessions.iter().map(|s| &s.session_id).collect::<Vec<_>>(),
                    }),
                },
            )
            .await?;
            task_ids.insert(batch.batch_key.clone(), task.id);
        }

        // Validate binding upfront and persist failure onto ledger (never silently return Ok).
        let binding = match resolve_capability_binding(ctx.kernel(), &self.contract).await {
            Ok(binding) => binding,
            Err(err) => {
                let code = err.code().to_string();
                let msg = err.to_string();
                for task_id in task_ids.values() {
                    let _ = transition_run_task(
                        pool,
                        task_id,
                        RunTaskStatus::Failed,
                        None,
                        Some(&code),
                        Some(&msg),
                    )
                    .await;
                }
                let _ = transition_run(
                    pool,
                    &run.id,
                    RunStatus::Failed,
                    Some(&serde_json::json!({
                        "batchesPlanned": batches.len(),
                        "batchesFailed": batches.len(),
                        "errorCode": code,
                    })),
                    Some(&code),
                    Some(&msg),
                )
                .await;
                return Err(err);
            }
        };

        let mut batches_succeeded = 0usize;
        let mut batches_failed = 0usize;
        let mut batches_cancelled = 0usize;
        let mut commits_applied = 0usize;
        let mut watermarks_advanced = 0usize;
        let mut last_error: Option<(String, String)> = None;

        for batch in &batches {
            let task_id = task_ids
                .get(&batch.batch_key)
                .expect("task created for batch");
            if ctx.cancellation().is_cancelled() {
                let _ = transition_run_task(
                    pool,
                    task_id,
                    RunTaskStatus::Cancelled,
                    None,
                    Some("cancelled"),
                    Some("cancelled before batch execution"),
                )
                .await;
                batches_cancelled += 1;
                continue;
            }

            let _ =
                transition_run_task(pool, task_id, RunTaskStatus::Running, None, None, None).await;

            let prompt = prepare::build_batch_prompt(batch);
            let spec = ExplorationSpec::new(
                self.contract.id.clone(),
                self.contract.default_slot,
                Some(prepare::MEMORY_COGNITION_SYSTEM_PROMPT.to_string()),
                prompt,
                self.contract.tools.clone(),
                DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
            );
            let allowed_sessions = batch.session_id_set();
            let batch_turn_counts = batch.session_turn_counts();
            let existing_node_ids = batch.existing_node_ids.clone();
            let exploration = execute_exploration(ctx, &self.contract, spec, |raw_text| {
                verify::verify_batch_output(
                    raw_text,
                    &allowed_sessions,
                    &batch_turn_counts,
                    &existing_node_ids,
                )
            })
            .await;

            match exploration {
                Ok(res) => {
                    let _ = record_run_attempt(
                        pool,
                        &NewRunAttemptInput {
                            run_id: &run.id,
                            task_id: Some(task_id),
                            attempt_no: 1,
                            provider_instance_id: Some(res.meta.instance_id.as_str()),
                            model_id: res.meta.requested_model.as_deref(),
                            structured_output_mode: res
                                .meta
                                .structured_output_mode
                                .map(structured_output_mode_str),
                            stop_reason: res.meta.stop_reason.map(stop_reason_str),
                            repair_count: i64::from(res.meta.repair_attempts),
                            elapsed_ms: Some(
                                i64::try_from(res.meta.elapsed_ms).unwrap_or(i64::MAX),
                            ),
                            usage_json: res
                                .meta
                                .usage
                                .as_ref()
                                .and_then(|u| serde_json::to_value(u).ok()),
                            error_code: None,
                            error_message: None,
                        },
                    )
                    .await;

                    match commit::commit_verified_batch(ctx, batch, res.output).await {
                        Ok(counts) => {
                            commits_applied += counts.commits_applied;
                            watermarks_advanced += counts.watermarks_advanced;
                            batches_succeeded += 1;
                            let _ = transition_run_task(
                                pool,
                                task_id,
                                RunTaskStatus::Succeeded,
                                Some(&serde_json::json!({
                                    "commitsApplied": counts.commits_applied,
                                    "watermarksAdvanced": counts.watermarks_advanced,
                                })),
                                None,
                                None,
                            )
                            .await;
                        }
                        Err(err) => {
                            let code = err.code().to_string();
                            let msg = err.to_string();
                            batches_failed += 1;
                            last_error = Some((code.clone(), msg.clone()));
                            let _ = transition_run_task(
                                pool,
                                task_id,
                                RunTaskStatus::Failed,
                                None,
                                Some(&code),
                                Some(&msg),
                            )
                            .await;
                        }
                    }
                }
                Err(err) => {
                    let code = err.code().to_string();
                    let msg = err.to_string();
                    let _ = record_run_attempt(
                        pool,
                        &NewRunAttemptInput {
                            run_id: &run.id,
                            task_id: Some(task_id),
                            attempt_no: 1,
                            provider_instance_id: Some(binding.instance_id.as_str()),
                            model_id: binding.model.as_deref(),
                            structured_output_mode: None,
                            stop_reason: None,
                            repair_count: 0,
                            elapsed_ms: None,
                            usage_json: None,
                            error_code: Some(&code),
                            error_message: Some(&msg),
                        },
                    )
                    .await;
                    // Failed batch invariant: NEVER commit partial nodes or advance watermarks.
                    batches_failed += 1;
                    last_error = Some((code.clone(), msg.clone()));
                    let _ = transition_run_task(
                        pool,
                        task_id,
                        RunTaskStatus::Failed,
                        None,
                        Some(&code),
                        Some(&msg),
                    )
                    .await;
                }
            }
        }

        let summary_json = serde_json::json!({
            "projects": projects_scanned,
            "sessions": sessions_discovered,
            "batchesPlanned": batches.len(),
            "batchesSucceeded": batches_succeeded,
            "batchesFailed": batches_failed,
            "batchesCancelled": batches_cancelled,
            "commitsApplied": commits_applied,
            "watermarksAdvanced": watermarks_advanced,
        });
        let final_status =
            if ctx.cancellation().is_cancelled() || batches_cancelled > 0 && batches_failed == 0 {
                RunStatus::Cancelled
            } else if batches_failed > 0 {
                RunStatus::Failed
            } else {
                RunStatus::Succeeded
            };
        let (err_code, err_msg) = match &last_error {
            Some((c, m)) if batches_failed > 0 => (Some(c.as_str()), Some(m.as_str())),
            _ => (None, None),
        };
        let _ = transition_run(
            pool,
            &run.id,
            final_status,
            Some(&summary_json),
            err_code,
            err_msg,
        )
        .await;

        Ok(MemoryCognitionOutput {
            run_id: Some(run.id),
            dry_run: false,
            projects_scanned,
            sessions_discovered,
            batches_planned: batches.len(),
            batches_succeeded,
            batches_failed,
            batches_cancelled,
            commits_applied,
            watermarks_advanced,
            previews,
        })
    }
}

#[async_trait]
impl RegisteredCapability for MemoryCognitionCapability {
    fn contract(&self) -> &CapabilityContract {
        &self.contract
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(MemoryCognitionInput))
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
        let parsed: MemoryCognitionInput = serde_json::from_value(input).map_err(|err| {
            AppError::Validation(format!("invalid memory.cognition input: {err}"))
        })?;
        let output = self.run(ctx, parsed).await?;
        serde_json::to_value(output)
            .map_err(|err| AppError::External(format!("failed to serialize output: {err}")))
    }
}

#[cfg(test)]
#[path = "memory_cognition_tests.rs"]
mod tests;
