use std::collections::{BTreeSet, HashSet};

use asset_core::contracts::agents::ResolvedAiBinding;
use asset_core::contracts::DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES;

use super::types::channel_str;
use super::{commit, prepare, prompt_builder, verify};
use crate::capabilities::{stop_reason_str, structured_output_mode_str};
use crate::engine::{
    execute_exploration, CapabilityContract, CapabilityExecContext, ExplorationSpec,
};
use crate::runs::{record_run_attempt, transition_run_task, NewRunAttemptInput, RunTaskStatus};

pub(super) struct BatchLoopState {
    pub(super) batches_succeeded: usize,
    pub(super) batches_failed: usize,
    pub(super) batches_cancelled: usize,
    pub(super) commits_applied: usize,
    pub(super) node_updates_applied: usize,
    pub(super) watermarks_advanced: usize,
    pub(super) fallback_count: usize,
    pub(super) channels_used: BTreeSet<String>,
    pub(super) all_sync_entries: Vec<memory::LastSyncNodeEntry>,
    pub(super) processed_session_ids: HashSet<String>,
    pub(super) blocked_session_ids: HashSet<String>,
    pub(super) last_error: Option<(String, String)>,
}

impl Default for BatchLoopState {
    fn default() -> Self {
        Self {
            batches_succeeded: 0,
            batches_failed: 0,
            batches_cancelled: 0,
            commits_applied: 0,
            node_updates_applied: 0,
            watermarks_advanced: 0,
            fallback_count: 0,
            channels_used: BTreeSet::new(),
            all_sync_entries: Vec::new(),
            processed_session_ids: HashSet::new(),
            blocked_session_ids: HashSet::new(),
            last_error: None,
        }
    }
}

pub(super) async fn execute_single_batch(
    ctx: &CapabilityExecContext,
    contract: &CapabilityContract,
    binding: &ResolvedAiBinding,
    run_id: &str,
    task_id: &str,
    system_prompt: &str,
    batch: &mut prepare::PlannedBatch,
    state: &mut BatchLoopState,
) {
    let pool = ctx.kernel().pool();
    let _ = transition_run_task(pool, task_id, RunTaskStatus::Running, None, None, None).await;

    prepare::refresh_batch_project_state(ctx, batch).await;
    let prompt = prompt_builder::build_batch_prompt(batch);
    let mut spec = ExplorationSpec::new(
        contract.id.clone(),
        contract.default_slot,
        Some(system_prompt.to_string()),
        prompt,
        contract.tools.clone(),
        DEFAULT_CLI_POLICY_MAX_OUTPUT_BYTES,
    );
    spec.max_steps = batch.recommended_max_steps;

    let session_windows = batch.session_windows();
    let existing_node_topics = batch.existing_node_topics.clone();
    let exploration = execute_exploration(ctx, contract, spec, |raw_text| {
        verify::verify_batch_output(raw_text, &session_windows, &existing_node_topics)
    })
    .await;

    match exploration {
        Ok(res) => {
            let actual_channel = channel_str(res.channel);
            state.channels_used.insert(actual_channel.to_string());
            if res.channel_fallback_reason.is_some() {
                state.fallback_count += 1;
            }
            let _ = record_run_attempt(
                pool,
                &NewRunAttemptInput {
                    run_id,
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
                    elapsed_ms: Some(i64::try_from(res.meta.elapsed_ms).unwrap_or(i64::MAX)),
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
                Ok(summary) => {
                    state.commits_applied += summary.commits_applied;
                    state.node_updates_applied += summary.node_updates_applied;
                    state.watermarks_advanced += summary.watermarks_advanced;
                    state.all_sync_entries.extend(summary.sync_entries);
                    for s in &batch.sessions {
                        state.processed_session_ids.insert(s.session_id.clone());
                    }
                    state.batches_succeeded += 1;
                    let skipped_json: Vec<serde_json::Value> = summary
                        .skipped_records
                        .into_iter()
                        .map(|rec| {
                            serde_json::json!({
                                "sessionId": rec.session_id,
                                "shortId": rec.short_id,
                                "title": rec.title,
                                "reason": rec.reason,
                            })
                        })
                        .collect();
                    let _ = transition_run_task(
                        pool,
                        task_id,
                        RunTaskStatus::Succeeded,
                        Some(&serde_json::json!({
                            "actualChannel": actual_channel,
                            "channelFallbackReason": res.channel_fallback_reason,
                            "stepsTaken": res.steps_taken,
                            "commitsApplied": summary.commits_applied,
                            "nodeUpdatesApplied": summary.node_updates_applied,
                            "watermarksAdvanced": summary.watermarks_advanced,
                            "skippedSessions": skipped_json,
                        })),
                        None,
                        None,
                    )
                    .await;
                }
                Err(err) => {
                    let code = err.code().to_string();
                    let msg = err.to_string();
                    for s in &batch.sessions {
                        state.blocked_session_ids.insert(s.session_id.clone());
                    }
                    state.batches_failed += 1;
                    state.last_error = Some((code.clone(), msg.clone()));
                    let _ = transition_run_task(
                        pool,
                        task_id,
                        RunTaskStatus::Failed,
                        Some(&serde_json::json!({
                            "actualChannel": actual_channel,
                            "channelFallbackReason": res.channel_fallback_reason,
                            "stepsTaken": res.steps_taken,
                        })),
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
                    run_id,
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
            for s in &batch.sessions {
                state.blocked_session_ids.insert(s.session_id.clone());
            }
            state.batches_failed += 1;
            state.last_error = Some((code.clone(), msg.clone()));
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
