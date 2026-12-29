//! TaskPipeline scheduling and manual rebuild entrypoints for `memory.cognition`.

use agent_contracts::ExecutionCancellation;
use asset_core::contracts::{AppError, AppResult, InfraError};
use asset_core::tasks::task_view::TaskView;
use asset_core::tasks::{
    stages, PipelineDescriptor, TaskCapabilities, TaskKind, TaskOutput, TaskSpec,
};

use crate::capabilities::{run_memory_presync, MemoryCognitionCapability, MemoryCognitionInput};
use crate::runs::RunTriggerKind;
use crate::service::AiOrchestrationService;

impl AiOrchestrationService {
    /// Schedules a 3-stage ADR-0017 `TaskPipeline` for `memory.cognition` with single-flight locking.
    pub fn start_memory_cognition_task(&self, input: MemoryCognitionInput) -> AppResult<TaskView> {
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::MEMORY_COGNITION_PREPARE, "扫描未处理会话")
            .stage(stages::MEMORY_COGNITION_EXPLORE, "探索并验证记忆演进")
            .stage(stages::MEMORY_COGNITION_COMMIT, "提交主题树与水位")
            .build();
        let mut spec = TaskSpec::new(TaskKind::Memory, None)
            .with_title("更新项目记忆树")
            .with_category("memory/cognition")
            .with_conflict_key("memory:cognition")
            .with_pipeline(pipeline);
        spec.capabilities = Some(TaskCapabilities {
            cancellable: true,
            retryable: false,
            clearable: true,
        });

        let service = self.clone();
        let handle = self
            .kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let execution_cancel = ExecutionCancellation::new();
                let cancel_token = cx.cancellation().clone();
                let exec_cancel_for_watch = execution_cancel.clone();
                let watcher = tokio::spawn(async move {
                    cancel_token.cancelled().await;
                    exec_cancel_for_watch.cancel();
                });
                let ctx = service.build_exec_context(execution_cancel);
                let outcome = async {
                    let capability = MemoryCognitionCapability::new();
                    let (presync, batches) = {
                        let _stage = cx.enter_stage(stages::MEMORY_COGNITION_PREPARE);
                        if cx.is_cancelled() {
                            return Err(InfraError::Cancelled("后台任务已取消".to_string()));
                        }
                        let presync = if input.dry_run {
                            None
                        } else {
                            Some(run_memory_presync(&ctx, input.no_sync).await)
                        };
                        let batches = capability
                            .plan_batches_for_pipeline(&ctx, &input)
                            .await
                            .map_err(|err| InfraError::external(err.to_string()))?;
                        (presync, batches)
                    };
                    let result = {
                        let stage = cx.enter_stage(stages::MEMORY_COGNITION_EXPLORE);
                        if cx.is_cancelled() {
                            return Err(InfraError::Cancelled("后台任务已取消".to_string()));
                        }
                        let on_progress = |done: usize, total: usize, project_slug: &str| {
                            let current = done.saturating_add(1).min(total.max(1));
                            stage.set_progress(
                                done as u64,
                                Some(total as u64),
                                Some(format!("第 {current}/{total} 批 · {project_slug}")),
                            );
                        };
                        capability
                            .run_with_batches_and_progress(
                                &ctx,
                                input,
                                presync,
                                batches,
                                Some(&on_progress),
                            )
                            .await
                            .map_err(|err| InfraError::external(err.to_string()))?
                    };
                    {
                        let _stage = cx.enter_stage(stages::MEMORY_COGNITION_COMMIT);
                        if cx.is_cancelled()
                            || (result.batches_cancelled > 0 && result.batches_failed == 0)
                        {
                            return Err(InfraError::Cancelled("后台任务已取消".to_string()));
                        }
                        if result.batches_failed > 0 {
                            return Err(InfraError::external(format!(
                                "memory.cognition failed for {} of {} batch(es)",
                                result.batches_failed, result.batches_planned
                            )));
                        }
                    }
                    Ok(TaskOutput::new(result))
                }
                .await;
                watcher.abort();
                outcome
            })?;

        let snapshot = self
            .kernel
            .task_runtime()
            .get(&handle.task_id)
            .ok_or_else(|| {
                AppError::External("spawned memory cognition task missing from runtime".to_string())
            })?;
        Ok(TaskView::from_snapshot(&snapshot))
    }

    /// Rebuilds memory scope via pure re-projection (`ProjectionRepair`) or `memory.cognition`.
    /// Manual triggers always run when a valid AI binding exists (no `generationEnabled` blocking).
    pub async fn rebuild_memory_scope(
        &self,
        params: memory::MemoryScopeRebuildParams,
    ) -> AppResult<memory::MemoryRebuildResult> {
        let narrow_scope = params.scope.app_id.is_some()
            || params.scope.source_id.is_some()
            || params.scope.session_id.is_some();
        if narrow_scope {
            return Err(AppError::Validation(
                "Memory rebuild does not support app/source/session scopes".to_string(),
            ));
        }

        if matches!(
            params.reason,
            Some(memory::MemoryRebuildReason::ProjectionRepair)
        ) {
            let storage = self.memory.memory_storage();
            let _ = self.memory.reproject_memory_views(&storage).await?;
            return Ok(memory::MemoryRebuildResult {
                accepted: true,
                scheduled_task_ids: Vec::new(),
                target_watermark: None,
                reused: false,
            });
        }

        crate::engine::resolve_capability_binding(
            &self.kernel,
            MemoryCognitionCapability::new().contract(),
        )
        .await?;

        let project_slug = params
            .project_slug
            .or(params.project_path)
            .or(params.scope.project_path)
            .map(|p| {
                if p.contains('/') || p.contains('\\') {
                    memory::project_path_to_slug(&p)
                } else {
                    p
                }
            });
        let task = self.start_memory_cognition_task(MemoryCognitionInput {
            project_slug,
            no_sync: params.no_sync.unwrap_or(false),
            trigger_kind: Some(RunTriggerKind::Manual),
            ..Default::default()
        })?;
        Ok(memory::MemoryRebuildResult {
            accepted: true,
            scheduled_task_ids: vec![task.id],
            target_watermark: None,
            reused: false,
        })
    }

    /// Resets a single session's watermark and queues a targeted `memory.cognition` run for it.
    pub async fn retry_memory_cognition_session(
        &self,
        params: memory::MemorySessionRetryParams,
    ) -> AppResult<memory::MemoryRebuildResult> {
        let session_id = params.session_id.trim().to_string();
        if session_id.is_empty() {
            return Err(AppError::Validation(
                "session_id is required to retry memory cognition".to_string(),
            ));
        }
        crate::engine::resolve_capability_binding(
            &self.kernel,
            MemoryCognitionCapability::new().contract(),
        )
        .await?;
        self.memory
            .reset_memory_session_watermark(&session_id)
            .await?;
        let task = self.start_memory_cognition_task(MemoryCognitionInput {
            session_ids: Some(vec![session_id]),
            no_sync: params.no_sync.unwrap_or(false),
            trigger_kind: Some(RunTriggerKind::Manual),
            ..Default::default()
        })?;
        Ok(memory::MemoryRebuildResult {
            accepted: true,
            scheduled_task_ids: vec![task.id],
            target_watermark: None,
            reused: false,
        })
    }

    /// Queues a targeted retry for failed batches of a prior `memory.cognition` run.
    pub async fn retry_failed_memory_cognition_run(
        &self,
        params: crate::runs::RunIdParams,
    ) -> AppResult<memory::MemoryRebuildResult> {
        let run_id = params.run_id.trim().to_string();
        if run_id.is_empty() {
            return Err(AppError::Validation(
                "run_id is required to retry failed memory cognition batches".to_string(),
            ));
        }
        crate::engine::resolve_capability_binding(
            &self.kernel,
            MemoryCognitionCapability::new().contract(),
        )
        .await?;
        let task = self.start_memory_cognition_task(MemoryCognitionInput {
            retry_run_id: Some(run_id),
            trigger_kind: Some(RunTriggerKind::Manual),
            ..Default::default()
        })?;
        Ok(memory::MemoryRebuildResult {
            accepted: true,
            scheduled_task_ids: vec![task.id],
            target_watermark: None,
            reused: false,
        })
    }
}
