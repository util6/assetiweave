use asset_core::{
    contracts::{AppErrorView, AppResult},
    extensions::{LifecycleOp, LifecycleRequestKey, PackageIdentity, PackageKind, ResourceKey},
    tasks::{TaskSnapshot, TaskState},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

macro_rules! impl_basic_projection {
    ($ty:ty) => {
        impl BackgroundTaskProjection for $ty {
            fn project_with_runtime(mut self, runtime: &TaskSnapshot) -> Self {
                self.status = background_task_status(runtime.state);
                self.finished_at = runtime.finished_at.clone();
                if runtime.state == TaskState::Canceled {
                    self.result = None;
                    self.error = runtime_error_message(runtime);
                } else if runtime.state == TaskState::Failed && self.error.is_none() {
                    self.error = runtime_error_message(runtime);
                }
                if runtime.state == TaskState::Succeeded {
                    self.result = runtime.result.clone();
                    self.error = None;
                }
                self
            }
        }
    };
}

pub(crate) trait BackgroundTaskProjection: DeserializeOwned {
    fn project_with_runtime(self, runtime: &TaskSnapshot) -> Self;
}

pub(crate) fn runtime_error_message(snapshot: &TaskSnapshot) -> Option<AppErrorView> {
    snapshot.error.clone()
}

pub(crate) fn background_task_status(state: TaskState) -> BackgroundTaskStatus {
    match state {
        TaskState::Pending | TaskState::Running => BackgroundTaskStatus::Running,
        TaskState::Cancelling => BackgroundTaskStatus::Cancelling,
        TaskState::Succeeded => BackgroundTaskStatus::Completed,
        TaskState::Failed => BackgroundTaskStatus::Failed,
        TaskState::Canceled => BackgroundTaskStatus::Cancelled,
    }
}

pub(crate) fn extension_lifecycle_key(
    kind: PackageKind,
    package_id: &str,
    version: Option<&str>,
    action: &str,
) -> AppResult<LifecycleRequestKey> {
    let version = version.unwrap_or("0.0.0");
    let version = semver::Version::parse(version)
        .map_err(|error| asset_core::contracts::AppError::Validation(error.to_string()))?;
    Ok(LifecycleRequestKey {
        resource: ResourceKey::new(PackageIdentity {
            kind,
            package_id: package_id.to_string(),
            version,
        }),
        operation: match action {
            "install" => LifecycleOp::Install,
            "update" => LifecycleOp::Upgrade,
            "reinstall" => LifecycleOp::Install,
            "uninstall" => LifecycleOp::Remove,
            "enable" => LifecycleOp::Enable,
            "disable" => LifecycleOp::Disable,
            "probe" => LifecycleOp::Probe,
            _ => {
                return Err(asset_core::contracts::AppError::Validation(format!(
                    "unsupported lifecycle action: {action}"
                )))
            }
        },
    })
}

pub(crate) fn dedupe_non_empty(values: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

/// 后台异步任务的状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BackgroundTaskStatus {
    /// 任务正在后台运行中
    Running,
    /// 任务已收到取消请求，等待 worker 收敛
    Cancelling,
    /// 任务已成功完成
    Completed,
    /// 任务运行失败
    Failed,
    /// 任务已被用户取消
    Cancelled,
}
