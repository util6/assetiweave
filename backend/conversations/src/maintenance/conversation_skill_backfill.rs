//! ADR-0017 managed 2-stage pipeline for historical Skill invocation backfill (#534 / #536).
//!
//! Stage 1 (`CONVERSATION_SKILL_BACKFILL_RESYNC`): full version-driven sync of enabled
//! local conversation streams (skipping network pricing and built-in trailing reprojection),
//! collecting the synced session IDs.
//! Stage 2 (`CONVERSATION_SKILL_BACKFILL_REPROJECT`): offline JS reprojection covering every
//! remaining visible main session (including `missing = 1` sessions and legacy Codex
//! `codex.skill` card rescue) while keeping Prompt text and QA intact.

use std::collections::BTreeSet;

use asset_core::contracts::{AppError, AppResult};
use asset_core::tasks::{
    self, PipelineDescriptor, TaskAdmission, TaskHandle, TaskKind, TaskOutput, TaskSpec, TaskState,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::conversation_merge::to_infra_error;
use crate::model::ConversationSyncMode;
use crate::params::ConversationSyncParams;
use crate::service::ConversationsService;
use crate::sync::conversation_sync_pipeline::{
    collect_synced_session_ids_with_prefix, ConversationSyncOptions,
};

pub const CONVERSATION_SKILL_BACKFILL_CATEGORY: &str = "conversation/skill_backfill";

/// Lightweight summary persisted in `TaskSnapshot::result`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSkillBackfillSummary {
    pub synced_sessions: usize,
    pub sync_errors: usize,
    pub reprojected_sessions: usize,
    pub updated_sessions: usize,
    pub skipped_sessions: usize,
    pub failed_sessions: usize,
}

impl ConversationSkillBackfillSummary {
    pub fn summary_label(&self) -> String {
        format!(
            "回扫完成：同步 {} 个现存会话（错误 {}），离线重投影 {} 个（更新 {} / 跳过 {} / 失败 {}）",
            self.synced_sessions,
            self.sync_errors,
            self.reprojected_sessions,
            self.updated_sessions,
            self.skipped_sessions,
            self.failed_sessions
        )
    }
}

fn collect_sync_error_count(sync_result: &Value) -> usize {
    sync_result
        .get("errors")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

impl ConversationsService {
    /// Start an ADR-0017 managed 2-stage historical Skill invocation backfill task.
    pub fn start_conversation_skill_backfill_task(
        &self,
    ) -> AppResult<TaskHandle<ConversationSkillBackfillSummary>> {
        let pipeline = PipelineDescriptor::builder()
            .stage(
                tasks::stages::CONVERSATION_SKILL_BACKFILL_RESYNC,
                "同步磁盘现存会话并刷新 Skill 调用",
            )
            .stage(
                tasks::stages::CONVERSATION_SKILL_BACKFILL_REPROJECT,
                "离线重投影缺失原文件会话并抢救旧 Codex 卡片",
            )
            .build();
        let spec = TaskSpec::new(
            TaskKind::ConversationDataMaintenance,
            Some("conversation-skill-backfill".to_string()),
        )
        .with_admission(TaskAdmission::Managed)
        .with_category(CONVERSATION_SKILL_BACKFILL_CATEGORY)
        .with_title("回扫历史会话 Skill 调用")
        .with_pipeline(pipeline);

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let cancellation = cx.cancellation();

                let (synced_ids, sync_errors) = {
                    let mut stage =
                        cx.enter_stage(tasks::stages::CONVERSATION_SKILL_BACKFILL_RESYNC);
                    if cancellation.is_cancelled() {
                        return Err(asset_core::contracts::infra_error::InfraError::Cancelled(
                            "conversation skill backfill cancelled before resync".to_string(),
                        ));
                    }
                    let mut last_progress: Option<(u64, u64)> = None;
                    let sync_value = service
                        .sync_conversations_with_control_and_options(
                            ConversationSyncParams {
                                source_id: None,
                                adapter_id: None,
                                record_kind: Some("session".to_string()),
                                mode: ConversationSyncMode::Full,
                                dry_run: false,
                            },
                            Some(&cancellation),
                            None,
                            &mut |completed, total, note, _| {
                                let c = u64::try_from(completed).unwrap_or(0);
                                let t = u64::try_from(total).unwrap_or(0);
                                last_progress = Some((c, t));
                                stage.progress(c, Some(t), note);
                            },
                            ConversationSyncOptions {
                                skip_price_lookup: true,
                                skip_legacy_reprojection: true,
                            },
                        )
                        .await
                        .map_err(to_infra_error)?;
                    let ids: BTreeSet<String> = sync_value
                        .get("results")
                        .and_then(Value::as_array)
                        .map(|items| {
                            collect_synced_session_ids_with_prefix(items, "conversation-session")
                        })
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                    let errors = collect_sync_error_count(&sync_value);
                    stage.record_metric("synced_sessions", u64::try_from(ids.len()).unwrap_or(0));
                    stage.record_metric("sync_errors", u64::try_from(errors).unwrap_or(0));
                    if errors > 0 {
                        stage.record_failure(
                            "skill_backfill_resync_partial",
                            format!("现存会话同步存在 {errors} 项错误"),
                            true,
                        );
                    }
                    let (final_current, final_total) = match last_progress {
                        Some((_, total)) if total > 0 => (total, total),
                        _ => (1, 1),
                    };
                    stage.progress(
                        final_current,
                        Some(final_total),
                        Some(format!(
                            "现存会话同步完成：{} 个（错误 {}）",
                            ids.len(),
                            errors
                        )),
                    );
                    (ids, errors)
                };

                if cancellation.is_cancelled() {
                    return Err(asset_core::contracts::infra_error::InfraError::Cancelled(
                        "conversation skill backfill cancelled before reproject".to_string(),
                    ));
                }

                let reproject_report = {
                    let mut stage =
                        cx.enter_stage(tasks::stages::CONVERSATION_SKILL_BACKFILL_REPROJECT);
                    let report = service
                        .reproject_legacy_stored_sessions_with_progress(
                            None,
                            None,
                            &synced_ids,
                            Some(&cancellation),
                            &mut |processed, total, note| {
                                stage.progress(
                                    u64::try_from(processed).unwrap_or(0),
                                    Some(u64::try_from(total).unwrap_or(0)),
                                    note,
                                );
                            },
                        )
                        .await
                        .map_err(to_infra_error)?;
                    if report.updated_sessions > 0 {
                        service.kernel.notify_domain_events();
                    }
                    if report.failed_sessions > 0 {
                        stage.record_failure(
                            "skill_backfill_reproject_partial",
                            format!("离线重投影有 {} 个会话失败", report.failed_sessions),
                            true,
                        );
                    }
                    stage.record_metric(
                        "reprojected_sessions",
                        u64::try_from(report.scanned_sessions).unwrap_or(0),
                    );
                    stage.record_metric(
                        "updated_sessions",
                        u64::try_from(report.updated_sessions).unwrap_or(0),
                    );
                    stage.record_metric(
                        "skipped_sessions",
                        u64::try_from(report.skipped_unchanged_sessions).unwrap_or(0),
                    );
                    stage.record_metric(
                        "failed_sessions",
                        u64::try_from(report.failed_sessions).unwrap_or(0),
                    );
                    let scanned_u64 = u64::try_from(report.scanned_sessions).unwrap_or(0);
                    let (final_current, final_total) = if scanned_u64 == 0 {
                        (1, 1)
                    } else {
                        (scanned_u64, scanned_u64)
                    };
                    stage.progress(
                        final_current,
                        Some(final_total),
                        Some(format!(
                            "离线重投影完成：更新 {} / 跳过 {} / 失败 {}",
                            report.updated_sessions,
                            report.skipped_unchanged_sessions,
                            report.failed_sessions
                        )),
                    );
                    report
                };

                let summary = ConversationSkillBackfillSummary {
                    synced_sessions: synced_ids.len(),
                    sync_errors,
                    reprojected_sessions: reproject_report.scanned_sessions,
                    updated_sessions: reproject_report.updated_sessions,
                    skipped_sessions: reproject_report.skipped_unchanged_sessions,
                    failed_sessions: reproject_report.failed_sessions,
                };
                let label = summary.summary_label();
                Ok(TaskOutput::with_summary(summary, label))
            })
            .map_err(AppError::from)
    }

    /// Wait for a backfill task handle to finish and decode its summary.
    pub async fn wait_conversation_skill_backfill_task(
        &self,
        handle: &TaskHandle<ConversationSkillBackfillSummary>,
    ) -> AppResult<ConversationSkillBackfillSummary> {
        let snapshot = handle
            .wait_until_finished(self.kernel.task_runtime())
            .await
            .ok_or_else(|| {
                AppError::external("conversation skill backfill task terminated without snapshot")
            })?;
        match snapshot.state {
            TaskState::Succeeded => {
                let result = snapshot.result.ok_or_else(|| {
                    AppError::external(
                        "conversation skill backfill task succeeded without result payload",
                    )
                })?;
                serde_json::from_value(result).map_err(|err| {
                    AppError::external(format!(
                        "failed to decode conversation skill backfill result: {err}"
                    ))
                })
            }
            TaskState::Canceled => Err(AppError::Cancelled(
                "conversation skill backfill was cancelled".to_string(),
            )),
            _ => {
                if let Some(error) = snapshot.error {
                    Err(AppError::external(error.message))
                } else {
                    Err(AppError::external(
                        "conversation skill backfill failed without error details",
                    ))
                }
            }
        }
    }
}
