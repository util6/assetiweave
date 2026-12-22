use super::mounts::{BatchMountWorkflowInput, BatchMountWorkflowOutput};
use crate::backend::application::catalog::SkillsService;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::{
    MigrateTargetToManifestResult, RehydrateParams, RehydrateResult, SkillBatchMountOutcome,
};
use crate::backend::infrastructure::error::InfraError;
use crate::backend::infrastructure::tasks::{
    stages, PipelineDescriptor, TaskHandle, TaskKind, TaskOutput, TaskSpec,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateTargetPipelineSummary {
    pub target_id: String,
    pub dry_run: bool,
    pub migrated_count: usize,
    pub removed_symlink_count: usize,
    pub skipped_count: usize,
    pub verified: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RehydratePipelineSummary {
    pub dry_run: bool,
    pub source_count: usize,
    pub upstream_count: usize,
    pub rescanned_skill_count: usize,
    pub reconciled_target_count: usize,
    pub failed_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchMountPipelineSummary {
    pub mode: String,
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    pub target_count: usize,
}

fn skill_mount_pipeline_descriptor() -> PipelineDescriptor {
    PipelineDescriptor::builder()
        .stage(stages::SKILL_MOUNT_PREFLIGHT, "预检与冲突校验")
        .stage(stages::SKILL_MOUNT_APPLY, "执行批量应用与投影")
        .stage(stages::SKILL_MOUNT_VERIFY, "校验终态与状态一致性")
        .build()
}

fn summarize_workflow_output(output: &BatchMountWorkflowOutput) -> BatchMountPipelineSummary {
    match output {
        BatchMountWorkflowOutput::Explicit(res) => BatchMountPipelineSummary {
            mode: "explicit".to_string(),
            requested_count: res.requested_count,
            updated_count: res.updated_count,
            error_count: res.error_count,
            target_count: 1,
        },
        BatchMountWorkflowOutput::Group(res) => BatchMountPipelineSummary {
            mode: "group".to_string(),
            requested_count: res.requested_count,
            updated_count: res.updated_count,
            error_count: res.error_count,
            target_count: 1,
        },
        BatchMountWorkflowOutput::Exclusive(res) => {
            let requested = res.preview.mount.len() + res.preview.unmount.len();
            let errors = res.errors.len();
            BatchMountPipelineSummary {
                mode: "exclusive".to_string(),
                requested_count: requested,
                updated_count: requested.saturating_sub(errors),
                error_count: errors,
                target_count: 1,
            }
        }
    }
}

fn summarize_batch_outcome(outcome: &SkillBatchMountOutcome) -> BatchMountPipelineSummary {
    BatchMountPipelineSummary {
        mode: if outcome.enabled {
            "skill_batch_mount".to_string()
        } else {
            "skill_batch_unmount".to_string()
        },
        requested_count: outcome.requested_count,
        updated_count: outcome.updated_count,
        error_count: outcome.error_count,
        target_count: outcome.results.len(),
    }
}

impl SkillsService {
    pub fn start_batch_mount_pipeline(
        &self,
        input: BatchMountWorkflowInput,
    ) -> AppResult<TaskHandle<BatchMountPipelineSummary>> {
        let dedupe_key = match &input {
            BatchMountWorkflowInput::Explicit { profile_id, .. } => {
                format!("skill_mount:explicit:{profile_id}")
            }
            BatchMountWorkflowInput::Group {
                group_id,
                profile_id,
                enabled,
            } => format!("skill_mount:group:{group_id}:{profile_id}:{enabled}"),
            BatchMountWorkflowInput::Exclusive { profile_id, .. } => {
                format!("skill_mount:exclusive:{profile_id}")
            }
        };
        let spec = TaskSpec::new(TaskKind::BatchMount, Some(dedupe_key))
            .with_pipeline(skill_mount_pipeline_descriptor())
            .with_title("Skill 批量挂载流水线");

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_PREFLIGHT);
                    if cx.is_cancelled() {
                        return Err(InfraError::external(AppError::Cancelled(
                            "batch mount pipeline cancelled".to_string(),
                        )));
                    }
                    let profile_id = match &input {
                        BatchMountWorkflowInput::Explicit { profile_id, .. }
                        | BatchMountWorkflowInput::Group { profile_id, .. }
                        | BatchMountWorkflowInput::Exclusive { profile_id, .. } => {
                            profile_id.as_str()
                        }
                    };
                    super::profile_ops::load_target_profile_sqlx(service.kernel.pool(), profile_id)
                        .await
                        .map_err(InfraError::external)?
                        .ok_or_else(|| {
                            InfraError::external(AppError::NotFound(format!(
                                "profile not found: {profile_id}"
                            )))
                        })?;
                    stage.record_metric("preflight_ok", 1);
                }

                let output = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_APPLY);
                    let res = service
                        .run_batch_mount_workflow_with_progress(
                            input,
                            |completed, total, current_id| {
                                if cx.is_cancelled() {
                                    return Err(AppError::Cancelled(
                                        "batch mount pipeline cancelled".to_string(),
                                    ));
                                }
                                cx.progress().progress(
                                    completed as u64,
                                    Some(total as u64),
                                    Some(current_id),
                                );
                                Ok(())
                            },
                        )
                        .await
                        .map_err(InfraError::external)?;
                    let summary = summarize_workflow_output(&res);
                    stage.record_metric("updated_count", summary.updated_count as u64);
                    res
                };

                let summary = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_VERIFY);
                    let summary = summarize_workflow_output(&output);
                    stage.record_metric("error_count", summary.error_count as u64);
                    summary
                };

                let text = format!(
                    "批量挂载完成：更新 {} 项，失败 {} 项",
                    summary.updated_count, summary.error_count
                );
                Ok(TaskOutput::with_summary(summary, text))
            })
            .map_err(AppError::from)
    }

    pub fn start_skill_batch_mount_pipeline(
        &self,
        asset_ids: Vec<String>,
        profile_ids: Vec<String>,
        enabled: bool,
        dry_run: bool,
    ) -> AppResult<TaskHandle<BatchMountPipelineSummary>> {
        let dedupe_key = format!("skill_mount:multi:{}:{dry_run}", profile_ids.join(","));
        let spec = TaskSpec::new(TaskKind::BatchMount, Some(dedupe_key))
            .with_pipeline(skill_mount_pipeline_descriptor())
            .with_title("跨目标批量挂载 Skill");

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_PREFLIGHT);
                    if cx.is_cancelled() {
                        return Err(InfraError::external(AppError::Cancelled(
                            "skill batch mount cancelled".to_string(),
                        )));
                    }
                    stage.record_metric("requested_skills", asset_ids.len() as u64);
                    stage.record_metric("requested_targets", profile_ids.len() as u64);
                }

                let outcome = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_APPLY);
                    let outcome = service
                        .apply_skill_batch_mount(asset_ids, profile_ids, enabled, dry_run)
                        .await
                        .map_err(InfraError::external)?;
                    stage.record_metric("updated_count", outcome.updated_count as u64);
                    outcome
                };

                let summary = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_VERIFY);
                    let summary = summarize_batch_outcome(&outcome);
                    stage.record_metric("error_count", summary.error_count as u64);
                    summary
                };

                let text = format!(
                    "跨目标批量操作完成：更新 {} 项，失败 {} 项",
                    summary.updated_count, summary.error_count
                );
                Ok(TaskOutput::with_summary(summary, text))
            })
            .map_err(AppError::from)
    }

    pub fn start_migrate_target_to_manifest_pipeline(
        &self,
        target_id: String,
        dry_run: bool,
    ) -> AppResult<TaskHandle<MigrateTargetPipelineSummary>> {
        self.spawn_migrate_target_pipeline_inner(target_id, dry_run, None)
    }

    pub async fn run_migrate_target_pipeline_task(
        &self,
        target_id: String,
        dry_run: bool,
    ) -> AppResult<MigrateTargetToManifestResult> {
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let handle = self.spawn_migrate_target_pipeline_inner(target_id, dry_run, Some(tx))?;
        let task_id = handle.task_id().to_string();
        let snapshot = handle.wait_until_finished(self.kernel.task_runtime()).await;
        if let Ok(result) = rx.try_recv() {
            return Ok(result);
        }
        let message = snapshot
            .and_then(|s| s.error.map(|e| e.message))
            .unwrap_or_else(|| {
                format!("migrate_target_to_manifest pipeline task {task_id} failed")
            });
        Err(AppError::External(message))
    }

    fn spawn_migrate_target_pipeline_inner(
        &self,
        target_id: String,
        dry_run: bool,
        result_tx: Option<tokio::sync::oneshot::Sender<MigrateTargetToManifestResult>>,
    ) -> AppResult<TaskHandle<MigrateTargetPipelineSummary>> {
        let spec = TaskSpec::new(
            TaskKind::BatchMount,
            Some(format!("skill_mount:migrate:{target_id}:{dry_run}")),
        )
        .with_pipeline(skill_mount_pipeline_descriptor())
        .with_title("迁移旧软链至清单投影");

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_PREFLIGHT);
                    if cx.is_cancelled() {
                        return Err(InfraError::external(AppError::Cancelled(
                            "target migration cancelled".to_string(),
                        )));
                    }
                    super::profile_ops::load_target_profile_sqlx(service.kernel.pool(), &target_id)
                        .await
                        .map_err(InfraError::external)?
                        .ok_or_else(|| {
                            InfraError::external(AppError::NotFound(format!(
                                "target not found: {target_id}"
                            )))
                        })?;
                    stage.record_metric("target_validated", 1);
                }

                let result = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_APPLY);
                    let res = service
                        .migrate_target_to_manifest(&target_id, dry_run)
                        .await
                        .map_err(InfraError::external)?;
                    stage.record_metric("migrated_skills", res.migrated_skills.len() as u64);
                    stage.record_metric("removed_symlinks", res.removed_symlinks.len() as u64);
                    res
                };

                {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_VERIFY);
                    let reconciled = service
                        .reconcile_target(&target_id, true)
                        .await
                        .map_err(InfraError::external)?;
                    stage.record_metric("pending_drift", u64::from(!dry_run && reconciled.changed));
                }

                let summary = MigrateTargetPipelineSummary {
                    target_id: result.target_id.clone(),
                    dry_run: result.dry_run,
                    migrated_count: result.migrated_skills.len(),
                    removed_symlink_count: result.removed_symlinks.len(),
                    skipped_count: result.skipped_entries.len(),
                    verified: result.verified,
                };
                let text = format!(
                    "旧软链迁移完成：迁移 {} 个 Skill，清理 {} 个软链接",
                    summary.migrated_count, summary.removed_symlink_count
                );
                if let Some(tx) = result_tx {
                    let _ = tx.send(result);
                }
                Ok(TaskOutput::with_summary(summary, text))
            })
            .map_err(AppError::from)
    }

    pub fn start_rehydrate_skills_pipeline(
        &self,
        params: RehydrateParams,
    ) -> AppResult<TaskHandle<RehydratePipelineSummary>> {
        self.spawn_rehydrate_skills_pipeline_inner(params, None)
    }

    pub async fn run_rehydrate_skills_pipeline_task(
        &self,
        params: RehydrateParams,
    ) -> AppResult<RehydrateResult> {
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let handle = self.spawn_rehydrate_skills_pipeline_inner(params, Some(tx))?;
        let task_id = handle.task_id().to_string();
        let snapshot = handle.wait_until_finished(self.kernel.task_runtime()).await;
        if let Ok(result) = rx.try_recv() {
            return Ok(result);
        }
        let message = snapshot
            .and_then(|s| s.error.map(|e| e.message))
            .unwrap_or_else(|| format!("rehydrate_skills pipeline task {task_id} failed"));
        Err(AppError::External(message))
    }

    fn spawn_rehydrate_skills_pipeline_inner(
        &self,
        params: RehydrateParams,
        result_tx: Option<tokio::sync::oneshot::Sender<RehydrateResult>>,
    ) -> AppResult<TaskHandle<RehydratePipelineSummary>> {
        let dedupe_key = format!(
            "skill_rehydrate:{}:{}",
            params.source_id.as_deref().unwrap_or("all"),
            params.dry_run
        );
        let spec = TaskSpec::new(TaskKind::RemoteSkillAcquire, Some(dedupe_key))
            .with_pipeline(skill_mount_pipeline_descriptor())
            .with_title("换机重建恢复 Skill 仓库与挂载");

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_PREFLIGHT);
                    if cx.is_cancelled() {
                        return Err(InfraError::external(AppError::Cancelled(
                            "rehydrate cancelled".to_string(),
                        )));
                    }
                    let preview = service
                        .rehydrate_skills(RehydrateParams {
                            dry_run: true,
                            reconcile: false,
                            ..params.clone()
                        })
                        .await
                        .map_err(InfraError::external)?;
                    stage.record_metric("planned_sources", preview.sources.len() as u64);
                    stage.record_metric("planned_upstreams", preview.upstreams.len() as u64);
                }

                let result = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_APPLY);
                    let res = service
                        .rehydrate_skills(params.clone())
                        .await
                        .map_err(InfraError::external)?;
                    stage.record_metric("rescanned_skills", res.rescanned_skill_count as u64);
                    stage.record_metric("reconciled_targets", res.reconcile_results.len() as u64);
                    res
                };

                let failed_count = {
                    let mut stage = cx.enter_stage(stages::SKILL_MOUNT_VERIFY);
                    let failed_sources = result
                        .sources
                        .iter()
                        .filter(|item| item.action == "failed")
                        .count();
                    let failed_upstreams = result
                        .upstreams
                        .iter()
                        .filter(|item| item.action == "failed")
                        .count();
                    let total_failed = failed_sources + failed_upstreams;
                    stage.record_metric("failed_count", total_failed as u64);
                    total_failed
                };

                let summary = RehydratePipelineSummary {
                    dry_run: result.dry_run,
                    source_count: result.sources.len(),
                    upstream_count: result.upstreams.len(),
                    rescanned_skill_count: result.rescanned_skill_count,
                    reconciled_target_count: result.reconcile_results.len(),
                    failed_count,
                };
                let text = format!(
                    "换机恢复完成：处理 {} 个仓库来源、{} 个上游散装项，同步 {} 个目标",
                    summary.source_count, summary.upstream_count, summary.reconciled_target_count
                );
                if let Some(tx) = result_tx {
                    let _ = tx.send(result);
                }
                Ok(TaskOutput::with_summary(summary, text))
            })
            .map_err(AppError::from)
    }
}

#[cfg(test)]
#[path = "pipelines_tests.rs"]
mod tests;
