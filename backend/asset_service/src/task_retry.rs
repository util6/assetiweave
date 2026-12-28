use crate::AppService;
use asset_core::contracts::*;
use asset_core::tasks::{TaskRetryParams, TaskView};

impl AppService {
    pub async fn retry_public_task(&self, params: TaskRetryParams) -> AppResult<TaskView> {
        let task_runtime = self.runtime.task_runtime();
        let snapshot = task_runtime
            .get(&params.task_id)
            .ok_or_else(|| AppError::NotFound(format!("任务不存在: {}", params.task_id)))?;

        if !snapshot.capabilities.retryable {
            return Err(AppError::Validation("该任务不支持重试".to_string()));
        }

        if snapshot.kind == asset_core::tasks::TaskKind::Memory {
            self.ai_orchestration
                .retry_memory_task(crate::memory::MemoryTaskRetryParams {
                    task_id: params.task_id.clone(),
                })
                .await?;

            if let Some(new_snapshot) = task_runtime.get(&params.task_id) {
                return Ok(TaskView::from_snapshot(&new_snapshot));
            }
            let mut retried_snapshot = snapshot;
            retried_snapshot.state = asset_core::tasks::TaskState::Pending;
            retried_snapshot.error = None;
            retried_snapshot.outcome = None;
            return Ok(TaskView::from_snapshot(&retried_snapshot));
        }

        Err(AppError::Validation("该任务当前不支持重试".to_string()))
    }
}
