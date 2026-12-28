use crate::AppService;
use asset_core::contracts::*;
use asset_core::tasks::task_view::{
    TaskCancelParams, TaskClearParams, TaskGetParams, TaskListParams, TaskView,
};
use asset_core::tasks::{CancelOutcome, TaskFilter};

impl AppService {
    pub fn list_public_tasks(&self, params: TaskListParams) -> AppResult<Vec<TaskView>> {
        let task_runtime = self.runtime.task_runtime();
        let active_only = params.active_only.unwrap_or(false);

        let filter = TaskFilter {
            kind: None,
            active_only,
            user_visible_only: true,
        };

        let mut snapshots = task_runtime.list(filter);

        // Sort: active tasks first, then by started_at descending (most recent first)
        snapshots.sort_by(|a, b| {
            b.state
                .is_active()
                .cmp(&a.state.is_active())
                .then_with(|| b.started_at.cmp(&a.started_at))
        });

        Ok(snapshots.iter().map(TaskView::from_snapshot).collect())
    }

    pub fn get_public_task(&self, params: TaskGetParams) -> AppResult<Option<TaskView>> {
        let task_runtime = self.runtime.task_runtime();
        let snapshot = task_runtime.get(&params.task_id);
        Ok(snapshot
            .filter(|s| s.user_visible || s.kind == asset_core::tasks::TaskKind::AiExecution)
            .as_ref()
            .map(TaskView::from_snapshot))
    }

    pub fn cancel_public_task(&self, params: TaskCancelParams) -> AppResult<TaskView> {
        let task_runtime = self.runtime.task_runtime();
        let snapshot = task_runtime
            .get(&params.task_id)
            .ok_or_else(|| AppError::NotFound(format!("任务不存在: {}", params.task_id)))?;

        if !snapshot.capabilities.cancellable {
            return Err(AppError::Validation("该任务不支持取消".to_string()));
        }

        match task_runtime.cancel(&params.task_id) {
            CancelOutcome::Requested(snapshot) | CancelOutcome::AlreadyFinished(snapshot) => {
                Ok(TaskView::from_snapshot(&snapshot))
            }
            CancelOutcome::NotFound => Err(AppError::NotFound(format!(
                "任务不存在: {}",
                params.task_id
            ))),
        }
    }

    pub fn clear_terminal_tasks(&self, params: TaskClearParams) -> AppResult<usize> {
        let task_runtime = self.runtime.task_runtime();
        if let Some(task_id) = &params.task_id {
            if let Some(snapshot) = task_runtime.get(task_id) {
                if !snapshot.state.is_terminal() {
                    return Err(AppError::Validation("不能清除尚未结束的任务".to_string()));
                }
                let removed = task_runtime.remove_terminal(task_id);
                return Ok(if removed.is_some() { 1 } else { 0 });
            }
            return Ok(0);
        }

        Ok(task_runtime.clear_terminal(None))
    }
}
