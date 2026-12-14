use std::sync::Arc;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, InfraError, InfraResult, PipelineDescriptor, TaskKind,
    TaskOutput, TaskSpec,
};
use agent_providers::{
    ExecutionCancellation, ModelVerificationResult, ProviderInstanceId, ProviderService,
};

use super::{check::task_view_from_handle, parse_instance_id};

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VerifyProviderInstanceModelParams {
    pub(crate) instance_id: String,
    /// `null` / blank means「follow the instance default model」; the service resolves it.
    #[serde(default)]
    pub(crate) model: Option<String>,
}

async fn run_model_verification(
    provider: Arc<ProviderService>,
    instance_id: ProviderInstanceId,
    model: String,
    cx: TaskContext,
) -> InfraResult<ModelVerificationResult> {
    let stage_metadata = serde_json::json!({
        "action": "verify_model",
        "instanceId": instance_id.as_str(),
        "model": model.as_str(),
    });

    let prepared = {
        let mut guard = cx.enter_stage(stages::PROVIDER_MODEL_VERIFY_PREPARE);
        guard.set_metadata(Some(stage_metadata.clone()));
        guard.progress(0, Some(1), Some("准备隔离验证会话".to_string()));
        match provider
            .prepare_model_verification(&instance_id, &model)
            .await
        {
            Ok(prepared) => {
                guard.set_metadata(Some(serde_json::json!({
                    "action": "verify_model",
                    "instanceId": instance_id.as_str(),
                    "model": model.as_str(),
                    "supportsEphemeralSession": prepared.supports_ephemeral_session,
                    "supportsNativeSessionDelete": prepared.supports_native_session_delete,
                })));
                guard.progress(1, Some(1), Some("验证上下文已就绪".to_string()));
                prepared
            }
            Err(error) => {
                let message = error.user_message();
                guard.record_failure(
                    stages::PROVIDER_MODEL_VERIFY_PREPARE,
                    message.clone(),
                    false,
                );
                return Err(InfraError::Validation(message));
            }
        }
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("模型验证已取消".to_string()));
    }

    let guard = cx.enter_stage(stages::PROVIDER_MODEL_VERIFY_EXECUTE);
    guard.set_metadata(Some(stage_metadata));
    guard.progress(
        0,
        Some(1),
        Some(format!("正在实测模型 {}", prepared.requested_model)),
    );
    let exec_cancel = ExecutionCancellation::new();
    let token = cx.cancellation();
    let bridge_cancel = exec_cancel.clone();
    let watcher = tokio::spawn(async move {
        token.cancelled().await;
        bridge_cancel.cancel();
    });
    let result = provider
        .execute_model_verification_with_cancellation(prepared, exec_cancel)
        .await;
    watcher.abort();
    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("模型验证已取消".to_string()));
    }
    let done_label = if result.verified {
        "模型实测完成"
    } else {
        "模型实测未通过"
    };
    guard.progress(1, Some(1), Some(done_label.to_string()));
    Ok(result)
}

/// Runs a manual, isolated one-shot smoke test against one `(instanceId, model)` pair
/// via the two-stage ADR-0017 task pipeline.
///
/// A missing or blank `model` means「follow the instance default model」and is resolved by the
/// service during the prepare stage. This command never runs on its own: it is only reached
/// when the user clicks「测试当前绑定」.
#[tauri::command]
pub(crate) fn verify_provider_instance_model(
    state: State<'_, AppState>,
    params: VerifyProviderInstanceModelParams,
) -> RuntimeAppResult<TaskView> {
    let instance_id = parse_instance_id(&params.instance_id)?;
    let model = params.model.unwrap_or_default().trim().to_string();
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);

    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_MODEL_VERIFY_PREPARE, "准备隔离验证")
        .stage(stages::PROVIDER_MODEL_VERIFY_EXECUTE, "执行模型实测")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!(
            "provider_verify:{}:{}",
            instance_id,
            if model.is_empty() { "default" } else { &model }
        )),
    )
    .with_title("验证模型可用性")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx| async move {
        let result = run_model_verification(provider, instance_id, model, cx).await?;
        let summary = if result.verified {
            format!("模型验证通过：{}", result.requested_model)
        } else {
            format!("模型验证未通过：{}", result.requested_model)
        };
        let payload = serde_json::to_value(&result)
            .map_err(|error| InfraError::external(format!("序列化验证结果失败: {error}")))?;
        Ok(TaskOutput::with_summary(payload, summary))
    })?;
    task_view_from_handle(&state, handle)
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;
