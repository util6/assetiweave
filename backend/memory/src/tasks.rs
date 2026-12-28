use crate::params::{MemoryTaskGetParams, MemoryTaskListParams, MemoryTaskRetryParams};
use asset_core::contracts::{AppError, AppResult};
use serde_json::Value;

use super::types::MemoryTaskView;
use crate::service::MemoryService;
use asset_core::tasks::{CancelOutcome, TaskFilter, TaskKind, TaskState};

impl MemoryService {
    pub fn list_memory_task_views(
        &self,
        params: MemoryTaskListParams,
    ) -> AppResult<Vec<MemoryTaskView>> {
        let snapshots = self.kernel.task_runtime().list_for_tenant(
            "default",
            TaskFilter {
                kind: Some(TaskKind::Memory),
                active_only: params.active_only,
                ..Default::default()
            },
        );
        snapshots.into_iter().map(memory_task_view).collect()
    }

    pub fn get_memory_task_view(
        &self,
        params: MemoryTaskGetParams,
    ) -> AppResult<Option<MemoryTaskView>> {
        let snapshot = self
            .kernel
            .task_runtime()
            .get_for_tenant("default", &params.task_id);
        snapshot.map(memory_task_view).transpose()
    }

    pub fn cancel_memory_task_view(
        &self,
        params: MemoryTaskGetParams,
    ) -> AppResult<MemoryTaskView> {
        match self
            .kernel
            .task_runtime()
            .cancel_for_tenant("default", &params.task_id)
        {
            CancelOutcome::Requested(snapshot) | CancelOutcome::AlreadyFinished(snapshot) => {
                memory_task_view(snapshot)
            }
            CancelOutcome::NotFound => Err(AppError::NotFound(format!(
                "Memory task not found: {}",
                params.task_id
            ))),
        }
    }

    pub async fn retry_memory_task(
        &self,
        params: MemoryTaskRetryParams,
    ) -> AppResult<MemoryTaskView> {
        let snapshot = self
            .kernel
            .task_runtime()
            .get_for_tenant("default", &params.task_id)
            .ok_or_else(|| {
                AppError::NotFound(format!("Memory task not found: {}", params.task_id))
            })?;
        if snapshot.state.is_active() {
            return Err(AppError::Conflict(
                "Memory task is still active".to_string(),
            ));
        }
        let domain = snapshot
            .detail
            .get("domain")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                AppError::Validation("Memory task has no retryable domain".to_string())
            })?;
        if domain == "memory_pipeline" || params.task_id.starts_with("memory-pipeline:") {
            return Err(AppError::Validation(
                "legacy memory_pipeline tasks are retired; trigger a new memory cognition run"
                    .to_string(),
            ));
        }
        if domain == "memory_recall" {
            return Err(AppError::Validation(
                "memory_recall retries are orchestrated by ai_orchestration".to_string(),
            ));
        }
        Err(AppError::Validation(format!(
            "Memory domain '{}' does not support retry",
            domain
        )))
    }

    pub async fn wait_for_memory_task(&self, task_id: &str) -> AppResult<Option<MemoryTaskView>> {
        let task_runtime = self.kernel.task_runtime();
        let mut rx = task_runtime.subscribe();
        if let Some(snap) = task_runtime.get_for_tenant("default", task_id) {
            if snap.state.is_terminal() {
                return Ok(Some(memory_task_view(snap)?));
            }
        }
        while let Ok(snap) = rx.recv().await {
            if snap.task_id == task_id && snap.state.is_terminal() {
                return Ok(Some(memory_task_view(snap)?));
            }
        }
        self.get_memory_task_view(MemoryTaskGetParams {
            task_id: task_id.to_string(),
        })
    }
}

pub fn memory_task_view(snapshot: asset_core::tasks::TaskSnapshot) -> AppResult<MemoryTaskView> {
    let status = match snapshot.state {
        TaskState::Pending => "pending",
        TaskState::Running => "running",
        TaskState::Cancelling => "cancelling",
        TaskState::Succeeded => "succeeded",
        TaskState::Failed => "failed",
        TaskState::Canceled => "cancelled",
    };
    let kind = match snapshot.kind {
        TaskKind::Memory => "memory",
        _ => return Err(AppError::Validation("not a Memory task".to_string())),
    };
    Ok(MemoryTaskView {
        id: snapshot.task_id,
        status: status.to_string(),
        kind: kind.to_string(),
        progress: snapshot.progress,
        started_at: snapshot.started_at,
        finished_at: snapshot.finished_at,
        result: snapshot.result,
        error: snapshot.error,
        detail: snapshot.detail,
    })
}
