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
use agent_providers::{ProviderInstanceId, ProviderService, ProviderStatusSnapshot};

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
/// Stage 1 (`PROVIDER_PROBE_CONNECT`) performs an active handshake probe (`probe_active`)
/// to verify live reachability/auth; failures are recorded on the stage without aborting
/// because stage 2 (`PROVIDER_PROBE_MODELS`) writes the reconciled snapshot (including
/// retained cached models and usage). Task output returns only a compact summary JSON per ADR-0017.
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
        guard.progress(0, Some(1), Some("握手连接探测".to_string()));
        match provider.probe_active(&instance_id).await {
            Ok(snapshot) => {
                guard.record_metric("provider_installed", u64::from(snapshot.installed));
                guard.progress(1, Some(1), Some("连接探测完成".to_string()));
            }
            Err(error) => {
                guard.progress(
                    1,
                    Some(1),
                    Some(format!("连接探测异常：{}", error.user_message())),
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
        "modelCount": snapshot.models.len(),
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
        .stage(stages::PROVIDER_PROBE_CONNECT, "握手连接探测")
        .stage(stages::PROVIDER_PROBE_MODELS, "刷新动态模型")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("provider_probe:{}", instance_id)),
    )
    .with_title("运行时探活")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx| async move {
        let snapshot = run_provider_probe(provider, instance_id, cx).await?;
        Ok(TaskOutput::with_summary(
            probe_summary(&snapshot),
            "运行时探活完成",
        ))
    })?;
    task_view_from_handle(&state, handle)
}
