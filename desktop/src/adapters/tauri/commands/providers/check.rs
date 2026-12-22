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
    ProviderHealthState, ProviderInstanceId, ProviderService, ProviderStatusSnapshot,
};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderInstanceParams {
    pub(crate) instance_id: String,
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
        "available": snapshot.available,
        "authStatus": snapshot.auth_status,
        "probeState": snapshot.capabilities.probe_state,
        "modelCount": snapshot.models.len(),
        "modelsRetained": snapshot.models_retained,
        "errorCode": snapshot.error_code,
    })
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
