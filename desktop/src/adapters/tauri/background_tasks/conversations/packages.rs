//! Conversations Background Tasks: Packages & Scripts

use super::super::BackgroundTaskRegistry;
use super::super::{
    background_task_status, extension_lifecycle_key, runtime_error_message,
    BackgroundTaskProjection, BackgroundTaskStatus,
};
use crate::backend::{
    application::{
        AppResult, ConversationAdapterPackageInstallParams,
        ConversationAdapterPackageUninstallParams, ConversationScriptInstallParams,
    },
    domain::AppErrorView,
    infrastructure::extensions::{LifecycleRequestKey, LifecycleReservationOutcome, PackageKind},
    infrastructure::tasks::{TaskKind, TaskSnapshot, TaskState},
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub(crate) struct ConversationScriptInstallTaskSnapshot {
    pub(crate) id: String,
    pub(crate) status: BackgroundTaskStatus,
    pub(crate) item_id: String,
    pub(crate) package_id: String,
    pub(crate) action: String,
    pub(crate) version: Option<String>,
    pub(crate) catalog_url: Option<String>,
    pub(crate) dry_run: bool,
    pub(crate) phase: Option<String>,
    pub(crate) started_at: String,
    pub(crate) finished_at: Option<String>,
    pub(crate) result: Option<Value>,
    pub(crate) error: Option<AppErrorView>,
}

impl ConversationScriptInstallTaskSnapshot {
    /// #340：适配器安装/升级改走 ADR-0017 流水线后，命令只需返回一个与旧结构体
    /// 兼容的「已受理」投影；真实阶段进度由统一 `task-updated` 事件推送。
    pub(crate) fn pipeline_started(
        task_id: &str,
        params: &ConversationAdapterPackageInstallParams,
        action: &str,
    ) -> Self {
        let package_id = params.package_id.trim().to_string();
        Self {
            id: task_id.to_string(),
            status: BackgroundTaskStatus::Running,
            item_id: package_id.clone(),
            package_id,
            action: action.to_string(),
            version: params.version.clone(),
            catalog_url: params.catalog_url.clone(),
            dry_run: params.dry_run,
            phase: Some(if action == "update" {
                "updating".to_string()
            } else {
                "installing".to_string()
            }),
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
            result: None,
            error: None,
        }
    }
}

impl BackgroundTaskRegistry {
    fn begin_conversation_script_projection(
        &self,
        snapshot: &ConversationScriptInstallTaskSnapshot,
        key: LifecycleRequestKey,
    ) -> AppResult<(ConversationScriptInstallTaskSnapshot, bool)> {
        match self.lifecycle.reserve(snapshot.id.clone(), key)? {
            LifecycleReservationOutcome::Existing(existing_id) => {
                Ok((self.projection(&existing_id)?, false))
            }
            LifecycleReservationOutcome::Started => {
                self.write_projection(&snapshot.id, snapshot)?;
                Ok((self.projection(&snapshot.id)?, true))
            }
        }
    }

    pub(crate) fn begin_conversation_script_install(
        &self,
        params: &ConversationScriptInstallParams,
    ) -> AppResult<(ConversationScriptInstallTaskSnapshot, bool)> {
        let item_id = params.item_id.trim().to_string();
        if item_id.is_empty() {
            return Err(crate::backend::application::AppError::Validation(
                "conversation script install requires an item id".to_string(),
            ));
        }
        let snapshot = ConversationScriptInstallTaskSnapshot {
            id: Uuid::new_v4().to_string(),
            status: BackgroundTaskStatus::Running,
            item_id: item_id.clone(),
            package_id: item_id,
            action: "install".to_string(),
            version: None,
            catalog_url: params.catalog_url.clone(),
            dry_run: params.dry_run,
            phase: Some("installing".to_string()),
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
            result: None,
            error: None,
        };
        self.begin_conversation_script_projection(
            &snapshot,
            extension_lifecycle_key(
                PackageKind::ConversationAdapter,
                &snapshot.package_id,
                snapshot.version.as_deref(),
                "install",
            )?,
        )
    }

    // #340 之后安装/升级走 ADR-0017 流水线，这两个 begin 壳仅保留给
    // 生命周期租户隔离单测使用（生产命令不再走外部注册轨道）。
    #[allow(dead_code)]
    pub(crate) fn begin_conversation_adapter_package_install(
        &self,
        params: &ConversationAdapterPackageInstallParams,
    ) -> AppResult<(ConversationScriptInstallTaskSnapshot, bool)> {
        self.begin_conversation_adapter_package_change(params, "install", "installing")
    }

    #[allow(dead_code)]
    pub(crate) fn begin_conversation_adapter_package_update(
        &self,
        params: &ConversationAdapterPackageInstallParams,
    ) -> AppResult<(ConversationScriptInstallTaskSnapshot, bool)> {
        self.begin_conversation_adapter_package_change(params, "update", "updating")
    }

    fn begin_conversation_adapter_package_change(
        &self,
        params: &ConversationAdapterPackageInstallParams,
        action: &str,
        phase: &str,
    ) -> AppResult<(ConversationScriptInstallTaskSnapshot, bool)> {
        let package_id = params.package_id.trim().to_string();
        if package_id.is_empty() {
            return Err(crate::backend::application::AppError::Validation(
                "conversation adapter package install requires a package id".to_string(),
            ));
        }
        let snapshot = ConversationScriptInstallTaskSnapshot {
            id: Uuid::new_v4().to_string(),
            status: BackgroundTaskStatus::Running,
            item_id: package_id.clone(),
            package_id,
            action: action.to_string(),
            version: params.version.clone(),
            catalog_url: params.catalog_url.clone(),
            dry_run: params.dry_run,
            phase: Some(phase.to_string()),
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
            result: None,
            error: None,
        };
        self.begin_conversation_script_projection(
            &snapshot,
            extension_lifecycle_key(
                PackageKind::ConversationAdapter,
                &snapshot.package_id,
                snapshot.version.as_deref(),
                action,
            )?,
        )
    }

    pub(crate) fn begin_conversation_adapter_package_uninstall(
        &self,
        params: &ConversationAdapterPackageUninstallParams,
    ) -> AppResult<(ConversationScriptInstallTaskSnapshot, bool)> {
        let package_id = params.package_id.trim().to_string();
        if package_id.is_empty() {
            return Err(crate::backend::application::AppError::Validation(
                "conversation adapter package uninstall requires a package id".to_string(),
            ));
        }
        let snapshot = ConversationScriptInstallTaskSnapshot {
            id: Uuid::new_v4().to_string(),
            status: BackgroundTaskStatus::Running,
            item_id: package_id.clone(),
            package_id,
            action: "uninstall".to_string(),
            version: None,
            catalog_url: None,
            dry_run: params.dry_run,
            phase: Some("uninstalling".to_string()),
            started_at: Utc::now().to_rfc3339(),
            finished_at: None,
            result: None,
            error: None,
        };
        self.begin_conversation_script_projection(
            &snapshot,
            extension_lifecycle_key(
                PackageKind::ConversationAdapter,
                &snapshot.package_id,
                None,
                "uninstall",
            )?,
        )
    }

    pub(crate) fn finish_conversation_script_install(
        &self,
        task_id: &str,
        result: AppResult<Value>,
    ) -> AppResult<ConversationScriptInstallTaskSnapshot> {
        let runtime = self.finish_external_task(task_id, result)?;
        let mut snapshot: ConversationScriptInstallTaskSnapshot = self.decode(&runtime)?;
        snapshot.result = runtime.result.clone();
        self.write_projection(task_id, &snapshot)?;
        self.projection(task_id)
    }

    pub(crate) fn conversation_script_install_snapshot(
        &self,
    ) -> AppResult<Option<ConversationScriptInstallTaskSnapshot>> {
        let mut snapshots = self.list_projections::<ConversationScriptInstallTaskSnapshot>(
            TaskKind::ExtensionLifecycle,
        )?;
        for runtime in self
            .task_runtime
            .list(crate::backend::infrastructure::tasks::TaskFilter {
                kind: Some(TaskKind::ScriptInstall),
                active_only: false,
                ..Default::default()
            })
        {
            if let Some(projected) = project_script_install_pipeline_snapshot(&runtime) {
                snapshots.push(projected);
            }
        }
        Ok(snapshots
            .into_iter()
            .max_by(|left, right| left.started_at.cmp(&right.started_at)))
    }
}

fn project_script_install_pipeline_snapshot(
    runtime: &TaskSnapshot,
) -> Option<ConversationScriptInstallTaskSnapshot> {
    let dedup = runtime.dedup_key.as_deref()?;
    let rest = dedup.strip_prefix("conversation-adapter:")?;
    let (dedup_action, dedup_package_id) = rest.split_once(':')?;
    let detail = runtime.detail.as_object();
    let package_id = detail
        .and_then(|map| map.get("package_id"))
        .and_then(Value::as_str)
        .unwrap_or(dedup_package_id)
        .to_string();
    let item_id = detail
        .and_then(|map| map.get("item_id"))
        .and_then(Value::as_str)
        .unwrap_or(&package_id)
        .to_string();
    let action = detail
        .and_then(|map| map.get("action"))
        .and_then(Value::as_str)
        .unwrap_or(dedup_action)
        .to_string();
    let version = detail
        .and_then(|map| map.get("version"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let catalog_url = detail
        .and_then(|map| map.get("catalog_url"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let dry_run = detail
        .and_then(|map| map.get("dry_run"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let status = background_task_status(runtime.state);
    let phase = match status {
        BackgroundTaskStatus::Running | BackgroundTaskStatus::Cancelling => Some(
            if action == "update" {
                "updating"
            } else {
                "installing"
            }
            .to_string(),
        ),
        _ => None,
    };
    Some(ConversationScriptInstallTaskSnapshot {
        id: runtime.task_id.clone(),
        status,
        item_id,
        package_id,
        action,
        version,
        catalog_url,
        dry_run,
        phase,
        started_at: runtime.started_at.clone(),
        finished_at: runtime.finished_at.clone(),
        result: if runtime.state == TaskState::Succeeded {
            runtime.result.clone()
        } else {
            None
        },
        error: if matches!(runtime.state, TaskState::Failed | TaskState::Canceled) {
            runtime_error_message(runtime)
        } else {
            None
        },
    })
}

impl_basic_projection!(ConversationScriptInstallTaskSnapshot);
