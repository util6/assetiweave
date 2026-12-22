use super::service::MemoryService;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use crate::backend::application::AppResult;

/// Rehydrate durable Session Memory work independently of the Memory page.
/// The loop only owns scheduling; SQLite owns leases, retries, watermarks,
/// and terminal state, so an interrupted process can be rebuilt safely.
pub fn start_session_memory_coordinator(service: MemoryService) {
    let cancellation = CancellationToken::new();
    let task_cancellation = cancellation.clone();
    let memory_runtime = Arc::clone(&service.memory);
    let task_runtime = service.kernel.task_runtime().clone();
    let service_for_loop = service;
    let runner = async move {
        const BASE_COORDINATOR_INTERVAL_SECS: u64 = 15;
        const MAX_COORDINATOR_BACKOFF_SECS: u64 = 60;
        let mut current_interval_secs = BASE_COORDINATOR_INTERVAL_SECS;

        while !task_cancellation.is_cancelled() {
            let service = service_for_loop.clone();
            let mut dispatched_any = false;
            let result: AppResult<()> = async {
                // 1. 检查当前是否已经有任何 Memory 流水线在运行
                let any_memory_pipeline_active = service
                    .kernel
                    .task_runtime()
                    .list(crate::backend::infrastructure::tasks::TaskFilter {
                        kind: Some(crate::backend::infrastructure::tasks::TaskKind::Memory),
                        active_only: true,
                        user_visible_only: false,
                    })
                    .iter()
                    .any(|t| t.task_id.starts_with("memory-pipeline"));

                if any_memory_pipeline_active || service.is_memory_pipeline_active() {
                    return Ok(());
                }

                // 2. 检查上一次 memory-pipeline 是否以失败告终，若是则进入冷却退避（避免死循环风暴）
                if let Some(last_pipeline) =
                    service.kernel.task_runtime().get("memory-pipeline:default")
                {
                    if last_pipeline.state
                        == crate::backend::infrastructure::tasks::TaskState::Failed
                    {
                        if let Some(finished_at_str) = last_pipeline.finished_at.as_deref() {
                            if let Ok(finished_at) =
                                chrono::DateTime::parse_from_rfc3339(finished_at_str)
                            {
                                let elapsed = chrono::Utc::now()
                                    .signed_duration_since(finished_at.with_timezone(&chrono::Utc));
                                if elapsed < chrono::Duration::seconds(180) {
                                    return Ok(());
                                }
                            }
                        }
                    }
                }

                let now = chrono::Utc::now();
                match service.has_pending_memory_work(now).await {
                    Ok(true) => {
                        if let Err(error) = service
                            .start_memory_pipeline(
                                super::memory_pipeline::MemoryPipelineParams::background(),
                            )
                            .await
                        {
                            tracing::warn!(
                                action = "memory.pipeline.background_dispatch",
                                error = %error,
                                "Memory background pipeline dispatch failed"
                            );
                        } else {
                            dispatched_any = true;
                        }
                    }
                    Ok(false) => {}
                    Err(error) => {
                        tracing::warn!(
                            action = "memory.pipeline.check_pending_work",
                            error = %error,
                            "Failed to check pending memory work"
                        );
                    }
                }
                if let Err(error) = service.recover_memory_recall_turns().await {
                    tracing::warn!(
                        action = "memory_recall.coordinator.recovery",
                        error = %error,
                        "Recall durable workflow reconciliation failed"
                    );
                }
                Ok(())
            }
            .await;

            if let Err(error) = result {
                tracing::warn!(
                    action = "session_memory.coordinator",
                    error = %error,
                    "Session Memory tenant enumeration failed"
                );
                current_interval_secs =
                    (current_interval_secs * 2).min(MAX_COORDINATOR_BACKOFF_SECS);
            } else if dispatched_any {
                current_interval_secs = BASE_COORDINATOR_INTERVAL_SECS;
            } else {
                current_interval_secs =
                    (current_interval_secs + 15).min(MAX_COORDINATOR_BACKOFF_SECS);
            }

            for _ in 0..(current_interval_secs * 10) {
                if task_cancellation.is_cancelled() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    };
    let join = if let Some(handle) = task_runtime.runtime_handle() {
        handle.spawn(runner)
    } else if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn(runner)
    } else {
        tracing::warn!("No Tokio runtime handle available to start session memory coordinator");
        return;
    };
    memory_runtime.register_session_coordinator(cancellation, join);
}
