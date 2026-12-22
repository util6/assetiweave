use asset_service::AppService;
use std::sync::Arc;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, InfraError, InfraResult, PipelineDescriptor, TaskHandle,
    TaskKind, TaskOutput, TaskSpec,
};
use agent_providers::runtime::{ProgressCallback, ProviderProgress};
use agent_providers::{
    BatchRefreshItem, ConnectivityStatus, ProviderHealthState, ProviderInstanceId, ProviderService,
    ProviderStatusSnapshot,
};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderInstanceParams {
    pub(crate) instance_id: String,
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BatchProviderProbeParams {
    #[serde(default)]
    pub(crate) instance_ids: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) only_attention: bool,
}

/// Maps a dispatched `TaskHandle<T>` to the front-end `TaskView` snapshot.
pub(super) fn task_view_from_handle<T>(
    state: &AppState,
    handle: TaskHandle<T>,
) -> RuntimeAppResult<TaskView> {
    let snapshot = state
        .runtime
        .task_runtime()
        .get(handle.task_id())
        .ok_or_else(|| AppError::NotFound(format!("任务未找到: {}", handle.task_id())))?;
    Ok(TaskView::from_snapshot(&snapshot))
}

/// Runs the two-stage ACP probe as an ADR-0017 pipeline body.
///
/// Stage 1 (`PROVIDER_PROBE_CONNECT`) performs a lightweight passive preflight (`probe_passive`)
/// so the task checks installation/configuration without spawning a redundant active session.
/// Stage 2 (`PROVIDER_PROBE_MODELS`) executes a single `refresh_status` call (which probes,
/// discovers live models, and persists the reconciled snapshot). When the resulting snapshot is
/// unavailable or carries an error, this task fails honestly so the user sees a real failure
/// notification instead of a green completion toast.
async fn run_provider_probe(
    provider: Arc<ProviderService>,
    instance_id: ProviderInstanceId,
    cx: TaskContext,
) -> InfraResult<ProviderStatusSnapshot> {
    let driver = provider
        .get_instance(&instance_id)
        .await
        .ok()
        .map(|record| record.config.driver.as_str().to_string());
    let stage_metadata = serde_json::json!({
        "action": "probe",
        "instanceId": instance_id.as_str(),
        "driver": driver,
    });

    {
        let mut guard = cx.enter_stage(stages::PROVIDER_PROBE_CONNECT);
        guard.set_metadata(Some(stage_metadata.clone()));
        guard.progress(0, Some(1), Some("预检安装与配置".to_string()));
        match provider.probe_passive(&instance_id).await {
            Ok(snapshot) => {
                guard.record_metric("provider_installed", u64::from(snapshot.installed));
                guard.progress(1, Some(1), Some("预检完成".to_string()));
            }
            Err(error) => {
                guard.progress(
                    1,
                    Some(1),
                    Some(format!("预检异常：{}", error.user_message())),
                );
            }
        }
    }

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("运行时探活已取消".to_string()));
    }

    let progress_handle = cx.progress();
    let callback: ProgressCallback = Arc::new(move |frame: ProviderProgress| {
        progress_handle.progress(frame.completed, frame.total, frame.message.as_deref());
    });

    let mut guard = cx.enter_stage(stages::PROVIDER_PROBE_MODELS);
    guard.set_metadata(Some(stage_metadata));
    match provider.refresh_status(&instance_id, Some(callback)).await {
        Ok(snapshot)
            if !snapshot.available
                || snapshot.state == ProviderHealthState::Error
                || snapshot.error_code.is_some() =>
        {
            let code = snapshot.error_code.as_deref().unwrap_or("probe_failed");
            let detail = snapshot
                .message
                .as_deref()
                .filter(|msg| !msg.trim().is_empty())
                .unwrap_or("账号不可用或未能拉取实时模型列表");
            let message = format!("[{code}] {detail}");
            guard.record_failure("provider_probe_models", message.clone(), true);
            Err(InfraError::external(message))
        }
        Ok(snapshot) => Ok(snapshot),
        Err(error) => {
            let message = error.user_message();
            guard.record_failure("provider_probe_models", message.clone(), true);
            Err(InfraError::external(message))
        }
    }
}

fn probe_summary(snapshot: &ProviderStatusSnapshot) -> serde_json::Value {
    serde_json::json!({
        "instanceId": snapshot.instance_id.as_str(),
        "state": snapshot.state,
        "connectivity": snapshot.connectivity_status(),
        "available": snapshot.available,
        "authStatus": snapshot.auth_status,
        "probeState": snapshot.capabilities.probe_state,
        "modelCount": snapshot.models.len(),
        "modelsRetained": snapshot.models_retained,
        "errorCode": snapshot.error_code,
        "cooldownUntil": snapshot.cooldown_until,
    })
}

async fn run_batch_provider_probe(
    provider: Arc<ProviderService>,
    requested_ids: Option<Vec<ProviderInstanceId>>,
    only_attention: bool,
    cx: TaskContext,
) -> InfraResult<(usize, usize, usize, Vec<BatchRefreshItem>)> {
    let target_ids = {
        let mut guard = cx.enter_stage(stages::PROVIDER_PROBE_CONNECT);
        guard.progress(0, Some(1), Some("筛选待探活账号".to_string()));
        let base_ids = match requested_ids {
            Some(ids) if !ids.is_empty() => ids,
            _ => provider
                .list_instances()
                .await
                .map_err(|error| InfraError::external(error.user_message()))?
                .into_iter()
                .filter(|record| record.config.enabled)
                .map(|record| record.config.instance_id)
                .collect(),
        };
        let filtered = if only_attention {
            let mut attention = Vec::new();
            for id in base_ids {
                match provider.status_snapshot(&id).await {
                    Ok(snapshot)
                        if matches!(
                            snapshot.connectivity_status(),
                            ConnectivityStatus::Unverified
                                | ConnectivityStatus::AuthRequired
                                | ConnectivityStatus::Error
                        ) =>
                    {
                        attention.push(id);
                    }
                    Ok(_) => {}
                    Err(_) => attention.push(id),
                }
            }
            attention
        } else {
            base_ids
        };
        guard.record_metric("target_count", filtered.len() as u64);
        guard.progress(
            1,
            Some(1),
            Some(format!("已选定 {} 个账号", filtered.len())),
        );
        filtered
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("批量探活已取消".to_string()));
    }

    let mut guard = cx.enter_stage(stages::PROVIDER_PROBE_MODELS);
    if target_ids.is_empty() {
        guard.progress(1, Some(1), Some("没有需要探活的账号".to_string()));
        return Ok((0, 0, 0, Vec::new()));
    }
    let progress_handle = cx.progress();
    let callback: ProgressCallback = Arc::new(move |frame: ProviderProgress| {
        progress_handle.progress(frame.completed, frame.total, frame.message.as_deref());
    });
    let items = provider
        .refresh_statuses(&target_ids, Some(callback))
        .await
        .map_err(|error| InfraError::external(error.user_message()))?;
    let total = items.len();
    let connected = items
        .iter()
        .filter(|item| item.connectivity == ConnectivityStatus::Connected)
        .count();
    let failed = items
        .iter()
        .filter(|item| {
            matches!(
                item.connectivity,
                ConnectivityStatus::AuthRequired | ConnectivityStatus::Error
            )
        })
        .count();
    guard.record_metric("connected_count", connected as u64);
    guard.record_metric("failed_count", failed as u64);
    if total > 0 && connected == 0 && failed > 0 {
        let message = format!("批量探活全部失败：共 {total} 个账号，失败 {failed} 个");
        guard.record_failure(stages::PROVIDER_PROBE_MODELS, message.clone(), true);
        return Err(InfraError::external(message));
    }
    Ok((total, connected, failed, items))
}

/// Active handshake probe for one instance. Never blocks the caller: it spawns
/// the two-stage ADR-0017 task and returns the task handle view immediately.
/// The front end refreshes the workspace when the task reaches its terminal
/// structural frame (or when a `providers` `state-invalidated` event arrives).
#[tauri::command]
pub(crate) fn check_provider_runtime(
    state: State<'_, AppState>,
    params: ProviderInstanceParams,
) -> RuntimeAppResult<TaskView> {
    let instance_id = ProviderInstanceId::parse(&params.instance_id)
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);

    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_PROBE_CONNECT, "预检安装与配置")
        .stage(stages::PROVIDER_PROBE_MODELS, "探活并刷新实时模型")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("provider_probe:{}", instance_id)),
    )
    .with_title("运行时探活")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx| async move {
        let snapshot = run_provider_probe(provider, instance_id, cx).await?;
        let discovered_count = snapshot.models.iter().filter(|m| !m.is_custom).count();
        Ok(TaskOutput::with_summary(
            probe_summary(&snapshot),
            format!("探活成功，已刷新 {discovered_count} 个实时模型"),
        ))
    })?;
    task_view_from_handle(&state, handle)
}

/// Bounded-concurrency batch active probe across multiple (or all enabled) instances.
#[tauri::command]
pub(crate) fn check_provider_runtimes(
    state: State<'_, AppState>,
    params: Option<BatchProviderProbeParams>,
) -> RuntimeAppResult<TaskView> {
    let params = params.unwrap_or_default();
    let requested_ids = match params.instance_ids {
        Some(raw_ids) if !raw_ids.is_empty() => {
            let mut parsed = Vec::with_capacity(raw_ids.len());
            for raw in raw_ids {
                parsed.push(
                    ProviderInstanceId::parse(&raw)
                        .map_err(|error| AppError::Validation(error.to_string()))?,
                );
            }
            Some(parsed)
        }
        _ => None,
    };
    let only_attention = params.only_attention;
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);

    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_PROBE_CONNECT, "筛选待探活账号")
        .stage(stages::PROVIDER_PROBE_MODELS, "并发探活并刷新实时模型")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some("provider_probe:batch".to_string()),
    )
    .with_title("批量运行时探活")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx| async move {
        let (total, connected, failed, items) =
            run_batch_provider_probe(provider, requested_ids, only_attention, cx).await?;
        let payload = serde_json::json!({
            "total": total,
            "connected": connected,
            "failed": failed,
            "items": items.into_iter().map(|item| serde_json::json!({
                "instanceId": item.instance_id.as_str(),
                "connectivity": item.connectivity,
                "error": item.error,
            })).collect::<Vec<_>>(),
        });
        let summary = if total == 0 {
            "没有需要探活的账号".to_string()
        } else {
            format!("批量探活完成：已连通 {connected} / 共 {total}（失败 {failed}）")
        };
        Ok(TaskOutput::with_summary(payload, summary))
    })?;
    task_view_from_handle(&state, handle)
}
