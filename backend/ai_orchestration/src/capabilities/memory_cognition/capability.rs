use std::collections::{BTreeMap, HashSet};

use asset_core::contracts::{AppError, AppResult};
use async_trait::async_trait;

use super::batch_exec::{execute_single_batch, BatchExecParams, BatchLoopState};
use super::presync::{self, MemoryPresyncOutcome};
use super::types::{
    memory_cognition_contract, persist_last_sync_receipt, BatchProgressCallback,
    MemoryCognitionBatchPreview, MemoryCognitionInput, MemoryCognitionOutput,
    MEMORY_COGNITION_CAPABILITY_ID,
};
use super::{prepare, prompt_builder};
use crate::engine::{
    resolve_capability_binding, CapabilityContract, CapabilityExecContext, RegisteredCapability,
};
use crate::runs::{
    create_run, create_run_task, transition_run, transition_run_task, NewRunInput, NewRunTaskInput,
    RunStatus, RunTaskStatus, RunTriggerKind,
};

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
        let presync = if input.dry_run {
            None
        } else {
            Some(presync::run_memory_presync(ctx, input.no_sync).await)
        };
        let batches = prepare::plan_batches(ctx, &input).await?;
        self.run_with_batches_and_progress(ctx, input, presync, batches, None)
            .await
    }

    pub(crate) async fn plan_batches_for_pipeline(
        &self,
        ctx: &CapabilityExecContext,
        input: &MemoryCognitionInput,
    ) -> AppResult<Vec<prepare::PlannedBatch>> {
        prepare::plan_batches(ctx, input).await
    }

    pub(crate) async fn run_with_batches_and_progress(
        &self,
        ctx: &CapabilityExecContext,
        input: MemoryCognitionInput,
        presync: Option<MemoryPresyncOutcome>,
        mut batches: Vec<prepare::PlannedBatch>,
        on_progress: Option<&BatchProgressCallback<'_>>,
    ) -> AppResult<MemoryCognitionOutput> {
        let projects_scanned = batches
            .iter()
            .map(|b| b.project_slug.as_str())
            .collect::<HashSet<_>>()
            .len();
        let sessions_discovered: usize = batches.iter().map(|b| b.sessions.len()).sum();
        let previews: Vec<MemoryCognitionBatchPreview> = batches
            .iter()
            .map(|b| {
                let single = (b.sessions.len() == 1).then(|| &b.sessions[0]);
                MemoryCognitionBatchPreview {
                    batch_key: b.batch_key.clone(),
                    project_slug: b.project_slug.clone(),
                    session_ids: b.sessions.iter().map(|s| s.session_id.clone()).collect(),
                    window_start_turn: single.map(|s| s.window_start_turn),
                    window_end_turn: single.map(|s| s.window_end_turn),
                }
            })
            .collect();

        if input.dry_run || batches.is_empty() {
            return Ok(MemoryCognitionOutput {
                run_id: None,
                dry_run: input.dry_run,
                projects_scanned: if batches.is_empty() {
                    0
                } else {
                    projects_scanned
                },
                sessions_discovered,
                batches_planned: batches.len(),
                batches_succeeded: 0,
                batches_failed: 0,
                batches_cancelled: 0,
                commits_applied: 0,
                node_updates_applied: 0,
                watermarks_advanced: 0,
                presync,
                previews,
            });
        }

        let pool = ctx.kernel().pool();
        let locale = ctx
            .kernel()
            .backend_settings()
            .ok()
            .and_then(|s| s.locale)
            .unwrap_or(asset_core::runtime::app_settings::AppLocale::Zh);
        let system_prompt = prompt_builder::build_system_prompt(locale);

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
                    "presync": presync,
                }),
            },
        )
        .await?;
        let _ = transition_run(pool, &run.id, RunStatus::Running, None, None, None).await?;

        let mut task_ids: BTreeMap<String, String> = BTreeMap::new();
        for batch in &batches {
            let single = (batch.sessions.len() == 1).then(|| &batch.sessions[0]);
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
                        "windowStartTurn": single.map(|s| s.window_start_turn),
                        "windowEndTurn": single.map(|s| s.window_end_turn),
                        "sessions": batch.sessions.iter().map(|s| serde_json::json!({
                            "sessionId": s.session_id,
                            "shortId": s.short_id,
                            "title": s.title,
                            "turnCount": s.turn_count,
                            "currentWatermark": s.current_watermark,
                        })).collect::<Vec<_>>(),
                    }),
                },
            )
            .await?;
            task_ids.insert(batch.batch_key.clone(), task.id);
        }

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
                        "presync": presync,
                    })),
                    Some(&code),
                    Some(&msg),
                )
                .await;
                return Err(err);
            }
        };

        let total_batches = batches.len();
        let mut state = BatchLoopState::default();

        for (idx, batch) in batches.iter_mut().enumerate() {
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
                state.batches_cancelled += 1;
                continue;
            }
            if batch
                .sessions
                .iter()
                .any(|s| state.blocked_session_ids.contains(&s.session_id))
            {
                let code = "prior_window_failed".to_string();
                let msg =
                    "skipped because an earlier turn window for this session failed".to_string();
                state.batches_failed += 1;
                if state.last_error.is_none() {
                    state.last_error = Some((code.clone(), msg.clone()));
                }
                let _ = transition_run_task(
                    pool,
                    task_id,
                    RunTaskStatus::Failed,
                    None,
                    Some(&code),
                    Some(&msg),
                )
                .await;
                if let Some(cb) = on_progress {
                    cb(idx + 1, total_batches, &batch.project_slug);
                }
                continue;
            }

            if let Some(cb) = on_progress {
                cb(idx, total_batches, &batch.project_slug);
            }
            execute_single_batch(
                ctx,
                &self.contract,
                &binding,
                BatchExecParams {
                    run_id: &run.id,
                    task_id,
                    system_prompt: &system_prompt,
                },
                batch,
                &mut state,
            )
            .await;
            if let Some(cb) = on_progress {
                cb(idx + 1, total_batches, &batch.project_slug);
            }
        }

        if !state.all_sync_entries.is_empty() || !state.processed_session_ids.is_empty() {
            persist_last_sync_receipt(
                ctx,
                state.processed_session_ids.len(),
                state.commits_applied + state.node_updates_applied,
                state.all_sync_entries,
            )
            .await;
        }

        let summary_json = serde_json::json!({
            "projects": projects_scanned,
            "sessions": sessions_discovered,
            "batchesPlanned": total_batches,
            "batchesSucceeded": state.batches_succeeded,
            "batchesFailed": state.batches_failed,
            "batchesCancelled": state.batches_cancelled,
            "commitsApplied": state.commits_applied,
            "nodeUpdatesApplied": state.node_updates_applied,
            "watermarksAdvanced": state.watermarks_advanced,
            "channelsUsed": state.channels_used.into_iter().collect::<Vec<_>>(),
            "fallbackCount": state.fallback_count,
            "presync": presync,
        });
        let final_status = if ctx.cancellation().is_cancelled()
            || state.batches_cancelled > 0 && state.batches_failed == 0
        {
            RunStatus::Cancelled
        } else if state.batches_failed > 0 {
            RunStatus::Failed
        } else {
            RunStatus::Succeeded
        };
        let (err_code, err_msg) = match &state.last_error {
            Some((c, m)) if state.batches_failed > 0 => (Some(c.as_str()), Some(m.as_str())),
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
            batches_planned: total_batches,
            batches_succeeded: state.batches_succeeded,
            batches_failed: state.batches_failed,
            batches_cancelled: state.batches_cancelled,
            commits_applied: state.commits_applied,
            node_updates_applied: state.node_updates_applied,
            watermarks_advanced: state.watermarks_advanced,
            presync,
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
