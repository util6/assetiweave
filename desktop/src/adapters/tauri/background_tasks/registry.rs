use asset_core::{
    contracts::{AppErrorView, AppResult},
    extensions::LifecycleTaskCoordinator,
    tasks::{ExternalRegistrationOutcome, TaskFn, TaskKind, TaskRuntime, TaskSnapshot, TaskSpec},
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use super::projection::BackgroundTaskProjection;

pub(crate) struct BackgroundTaskRegistry {
    /// The backend TaskRuntime is the only mutable lifecycle authority. The
    /// Tauri layer stores no parallel task maps; its DTOs are serialized in
    /// `TaskSnapshot.detail` and projected on read.
    pub(in crate::adapters::tauri::background_tasks) task_runtime: TaskRuntime,
    pub(in crate::adapters::tauri::background_tasks) lifecycle: LifecycleTaskCoordinator,
}

#[derive(Default)]
pub(in crate::adapters::tauri::background_tasks) struct ProjectionRegistrationMeta {
    pub(in crate::adapters::tauri::background_tasks) title: Option<String>,
    pub(in crate::adapters::tauri::background_tasks) category: Option<String>,
}

impl Default for BackgroundTaskRegistry {
    fn default() -> Self {
        Self::with_task_runtime(TaskRuntime::new())
    }
}

impl BackgroundTaskRegistry {
    pub(crate) fn with_task_runtime(task_runtime: TaskRuntime) -> Self {
        Self {
            lifecycle: LifecycleTaskCoordinator::new(task_runtime.clone()),
            task_runtime,
        }
    }

    pub(crate) fn task_runtime(&self) -> Option<TaskRuntime> {
        Some(self.task_runtime.clone())
    }

    #[allow(dead_code)]
    pub(in crate::adapters::tauri::background_tasks) fn register_external_task(
        &self,
        kind: TaskKind,
        task_id: &str,
        dedup_key: Option<String>,
        conflict_keys: impl IntoIterator<Item = String>,
        detail: Value,
    ) -> AppResult<ExternalRegistrationOutcome> {
        self.register_external_task_for_tenant(
            None,
            kind,
            task_id,
            dedup_key,
            conflict_keys,
            detail,
        )
    }

    pub(in crate::adapters::tauri::background_tasks) fn register_external_task_for_tenant(
        &self,
        tenant_id: Option<&str>,
        kind: TaskKind,
        task_id: &str,
        dedup_key: Option<String>,
        conflict_keys: impl IntoIterator<Item = String>,
        detail: Value,
    ) -> AppResult<ExternalRegistrationOutcome> {
        let mut spec = match tenant_id {
            Some(tenant_id) => TaskSpec::new(kind, dedup_key).with_tenant_id(tenant_id),
            None => TaskSpec::global(kind, dedup_key),
        }
        .with_task_id(task_id.to_string())
        .with_conflict_keys(conflict_keys);
        spec.detail = detail;
        match self.task_runtime.register_external(spec)? {
            ExternalRegistrationOutcome::Started(snapshot) => Ok(self
                .task_runtime
                .activate_external(task_id, snapshot.detail)
                .map(ExternalRegistrationOutcome::Started)?),
            outcome @ ExternalRegistrationOutcome::Existing(_)
            | outcome @ ExternalRegistrationOutcome::Conflict(_) => Ok(outcome),
        }
    }

    pub(in crate::adapters::tauri::background_tasks) fn register_projection_for_tenant<
        T: Serialize,
    >(
        &self,
        tenant_id: Option<&str>,
        kind: TaskKind,
        task_id: &str,
        dedup_key: Option<String>,
        conflict_keys: impl IntoIterator<Item = String>,
        projection: &T,
    ) -> AppResult<ExternalRegistrationOutcome> {
        self.register_projection_for_tenant_with_meta(
            tenant_id,
            kind,
            task_id,
            ProjectionRegistrationMeta::default(),
            dedup_key,
            conflict_keys,
            projection,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::adapters::tauri::background_tasks) fn register_projection_for_tenant_with_meta<
        T: Serialize,
    >(
        &self,
        tenant_id: Option<&str>,
        kind: TaskKind,
        task_id: &str,
        meta: ProjectionRegistrationMeta,
        dedup_key: Option<String>,
        conflict_keys: impl IntoIterator<Item = String>,
        projection: &T,
    ) -> AppResult<ExternalRegistrationOutcome> {
        let detail = serde_json::to_value(projection)
            .map_err(|error| asset_core::contracts::AppError::External(error.to_string()))?;
        let mut spec = match tenant_id {
            Some(tenant_id) => TaskSpec::new(kind, dedup_key).with_tenant_id(tenant_id),
            None => TaskSpec::global(kind, dedup_key),
        }
        .with_task_id(task_id.to_string())
        .with_conflict_keys(conflict_keys);
        if let Some(t) = meta.title {
            spec = spec.with_title(t);
        }
        if let Some(c) = meta.category {
            spec = spec.with_category(c);
        }
        spec.detail = detail;
        match self.task_runtime.register_external(spec)? {
            ExternalRegistrationOutcome::Started(snapshot) => Ok(self
                .task_runtime
                .activate_external(task_id, snapshot.detail)
                .map(ExternalRegistrationOutcome::Started)?),
            outcome @ ExternalRegistrationOutcome::Existing(_)
            | outcome @ ExternalRegistrationOutcome::Conflict(_) => Ok(outcome),
        }
    }

    pub(in crate::adapters::tauri::background_tasks) fn finish_external_task(
        &self,
        task_id: &str,
        result: AppResult<Value>,
    ) -> AppResult<TaskSnapshot> {
        let result = result.map_err(AppErrorView::from);
        Ok(self.task_runtime.complete_external(task_id, result)?)
    }

    pub(in crate::adapters::tauri::background_tasks) fn finish_external_result(
        &self,
        task_id: &str,
        result: asset_core::contracts::AppResult<Value>,
    ) -> AppResult<TaskSnapshot> {
        let result = result.map_err(AppErrorView::from);
        Ok(self.task_runtime.complete_external(task_id, result)?)
    }

    pub(in crate::adapters::tauri::background_tasks) fn external_task_snapshot(
        &self,
        task_id: &str,
    ) -> AppResult<TaskSnapshot> {
        self.task_runtime.get(task_id).ok_or_else(|| {
            asset_core::contracts::AppError::NotFound(format!(
                "background task not found: {task_id}"
            ))
        })
    }

    pub(in crate::adapters::tauri::background_tasks) fn external_task_snapshot_for_tenant(
        &self,
        tenant_id: &str,
        task_id: &str,
    ) -> AppResult<TaskSnapshot> {
        self.task_runtime
            .get_for_tenant(tenant_id, task_id)
            .ok_or_else(|| {
                asset_core::contracts::AppError::NotFound(format!(
                    "background task not found: {task_id}"
                ))
            })
    }

    pub(in crate::adapters::tauri::background_tasks) fn decode<T: DeserializeOwned>(
        &self,
        runtime: &TaskSnapshot,
    ) -> AppResult<T> {
        serde_json::from_value(runtime.detail.clone()).map_err(|error| {
            asset_core::contracts::AppError::External(format!(
                "task projection {} could not be decoded: {error}",
                runtime.task_id
            ))
        })
    }

    pub(in crate::adapters::tauri::background_tasks) fn projection<T: BackgroundTaskProjection>(
        &self,
        task_id: &str,
    ) -> AppResult<T> {
        let runtime = self.external_task_snapshot(task_id)?;
        Ok(self.decode::<T>(&runtime)?.project_with_runtime(&runtime))
    }

    pub(in crate::adapters::tauri::background_tasks) fn projection_for_tenant<
        T: BackgroundTaskProjection,
    >(
        &self,
        tenant_id: &str,
        task_id: &str,
    ) -> AppResult<T> {
        let runtime = self.external_task_snapshot_for_tenant(tenant_id, task_id)?;
        Ok(self.decode::<T>(&runtime)?.project_with_runtime(&runtime))
    }

    pub(in crate::adapters::tauri::background_tasks) fn projection_from_runtime<
        T: BackgroundTaskProjection,
    >(
        &self,
        runtime: &TaskSnapshot,
    ) -> AppResult<T> {
        Ok(self.decode::<T>(runtime)?.project_with_runtime(runtime))
    }

    pub(in crate::adapters::tauri::background_tasks) fn write_projection<T: Serialize>(
        &self,
        task_id: &str,
        projection: &T,
    ) -> AppResult<()> {
        let detail = serde_json::to_value(projection)
            .map_err(|error| asset_core::contracts::AppError::External(error.to_string()))?;
        Ok(self
            .task_runtime
            .update_detail(task_id, detail)
            .map(|_| ())?)
    }

    pub(in crate::adapters::tauri::background_tasks) fn list_projections<
        T: BackgroundTaskProjection,
    >(
        &self,
        kind: TaskKind,
    ) -> AppResult<Vec<T>> {
        self.task_runtime
            .list(asset_core::tasks::TaskFilter {
                kind: Some(kind),
                active_only: false,
                ..Default::default()
            })
            .into_iter()
            .map(|runtime| self.projection_from_runtime(&runtime))
            .collect()
    }

    pub(in crate::adapters::tauri::background_tasks) fn list_projections_for_tenant<
        T: BackgroundTaskProjection,
    >(
        &self,
        tenant_id: &str,
        kind: TaskKind,
    ) -> AppResult<Vec<T>> {
        self.task_runtime
            .list_for_tenant(
                tenant_id,
                asset_core::tasks::TaskFilter {
                    kind: Some(kind),
                    active_only: false,
                    ..Default::default()
                },
            )
            .into_iter()
            .map(|runtime| self.projection_from_runtime(&runtime))
            .collect()
    }

    pub(in crate::adapters::tauri::background_tasks) fn cancel_external_task(
        &self,
        task_id: &str,
    ) -> AppResult<TaskSnapshot> {
        match self.task_runtime.cancel(task_id) {
            asset_core::tasks::CancelOutcome::Requested(snapshot)
            | asset_core::tasks::CancelOutcome::AlreadyFinished(snapshot) => Ok(snapshot),
            asset_core::tasks::CancelOutcome::NotFound => {
                Err(asset_core::contracts::AppError::NotFound(format!(
                    "background task not found: {task_id}"
                )))
            }
        }
    }

    pub(in crate::adapters::tauri::background_tasks) fn cancel_external_task_for_tenant(
        &self,
        tenant_id: &str,
        task_id: &str,
    ) -> AppResult<TaskSnapshot> {
        match self.task_runtime.cancel_for_tenant(tenant_id, task_id) {
            asset_core::tasks::CancelOutcome::Requested(snapshot)
            | asset_core::tasks::CancelOutcome::AlreadyFinished(snapshot) => Ok(snapshot),
            asset_core::tasks::CancelOutcome::NotFound => {
                Err(asset_core::contracts::AppError::NotFound(format!(
                    "background task not found: {task_id}"
                )))
            }
        }
    }

    pub(crate) fn spawn_extension_lifecycle(
        &self,
        task_id: &str,
        task: TaskFn,
    ) -> asset_core::contracts::AppResult<TaskSnapshot> {
        let detail = self
            .task_runtime
            .get(task_id)
            .map(|snapshot| snapshot.detail)
            .unwrap_or(Value::Null);
        Ok(self.lifecycle.spawn(task_id, detail, task)?)
    }

    pub(crate) fn has_running_tasks(&self) -> bool {
        self.task_runtime.has_active_tasks()
    }
}
