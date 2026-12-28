//! Pure state-transition rules for `capability_runs` and `capability_run_tasks`.

use asset_core::contracts::{AppError, AppResult};

use crate::runs::types::{RunStatus, RunTaskStatus};

pub const fn is_run_terminal(status: RunStatus) -> bool {
    matches!(
        status,
        RunStatus::Succeeded | RunStatus::Failed | RunStatus::Cancelled
    )
}

#[cfg(test)]
pub const fn is_task_terminal(status: RunTaskStatus) -> bool {
    matches!(
        status,
        RunTaskStatus::Succeeded
            | RunTaskStatus::Failed
            | RunTaskStatus::Skipped
            | RunTaskStatus::Cancelled
    )
}

pub const fn can_transition_run(from: RunStatus, to: RunStatus) -> bool {
    matches!(
        (from, to),
        (
            RunStatus::Queued,
            RunStatus::Running | RunStatus::Failed | RunStatus::Cancelled
        ) | (
            RunStatus::Running,
            RunStatus::AwaitingGate
                | RunStatus::Succeeded
                | RunStatus::Failed
                | RunStatus::Cancelled
        ) | (
            RunStatus::AwaitingGate,
            RunStatus::Running | RunStatus::Succeeded | RunStatus::Failed | RunStatus::Cancelled
        )
    )
}

pub const fn can_transition_task(from: RunTaskStatus, to: RunTaskStatus) -> bool {
    matches!(
        (from, to),
        (
            RunTaskStatus::Pending,
            RunTaskStatus::Running
                | RunTaskStatus::Skipped
                | RunTaskStatus::Failed
                | RunTaskStatus::Cancelled
        ) | (
            RunTaskStatus::Running,
            RunTaskStatus::Succeeded | RunTaskStatus::Failed | RunTaskStatus::Cancelled
        )
    )
}

pub fn ensure_run_transition(from: RunStatus, to: RunStatus) -> AppResult<()> {
    if can_transition_run(from, to) {
        Ok(())
    } else {
        Err(AppError::Conflict(format!(
            "illegal capability run transition: {} -> {}",
            from.as_str(),
            to.as_str()
        )))
    }
}

pub fn ensure_task_transition(from: RunTaskStatus, to: RunTaskStatus) -> AppResult<()> {
    if can_transition_task(from, to) {
        Ok(())
    } else {
        Err(AppError::Conflict(format!(
            "illegal capability run task transition: {} -> {}",
            from.as_str(),
            to.as_str()
        )))
    }
}
