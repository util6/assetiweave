use asset_service::AppService;
use tauri::{AppHandle, Emitter, State};

use crate::adapters::app_state::AppState;
use crate::adapters::tauri::background_tasks::{
    BackgroundTaskRegistry, ConversationDataMaintenanceTaskSnapshot,
};
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_core::contracts::BackgroundTaskGetParams;
use asset_core::contracts::*;
use asset_service::conversations::{
    ConversationDataAuditParams, ConversationDataRepairParams, ConversationDataRollbackParams,
};
use serde_json::Value;

fn start_conversation_data_maintenance_background(
    app: AppHandle,
    runtime: std::sync::Arc<asset_service::AppHost>,
    background_tasks: std::sync::Arc<BackgroundTaskRegistry>,
    operation: &'static str,
    audit_params: ConversationDataAuditParams,
    repair_params: Option<ConversationDataRepairParams>,
) -> RuntimeAppResult<ConversationDataMaintenanceTaskSnapshot> {
    let tenant_id = "default".to_string();
    let dry_run = repair_params
        .as_ref()
        .map(|params| params.dry_run)
        .unwrap_or(true);
    let (snapshot, should_start) = background_tasks
        .begin_conversation_data_maintenance_for_tenant(
            &tenant_id,
            operation,
            audit_params.source_id.clone(),
            audit_params.record_kind.clone(),
            dry_run,
        )?;
    if !should_start {
        return Ok(snapshot);
    }

    let task_id = snapshot.id.clone();
    let task_runtime = background_tasks
        .task_runtime()
        .ok_or_else(|| AppError::Conflict("TaskRuntime 未初始化".to_string()))?;
    let task_detail = task_runtime
        .get(&task_id)
        .map(|task| task.detail)
        .ok_or_else(|| AppError::NotFound(format!("background task not found: {task_id}")))?;
    let task_background_tasks = background_tasks.clone();
    let task_app = app.clone();
    let task_id_for_runtime = task_id.clone();
    let outcome = task_runtime.start_external_with(
        &task_id,
        task_detail,
        Box::new(move |context| {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let service = AppService::from_runtime(&runtime);
                let progress_tasks = task_background_tasks.clone();
                let progress_app = task_app.clone();
                let progress_task_id = task_id_for_runtime.clone();
                let mut on_progress =
                    move |completed_stage: usize, total_stage: usize, note: Option<String>| {
                        if let Ok(snapshot) = progress_tasks
                            .update_conversation_data_maintenance_progress(
                                &progress_task_id,
                                completed_stage,
                                total_stage,
                                note.clone(),
                            )
                        {
                            if let Err(error) = progress_app
                                .emit("conversation-data-maintenance-task-updated", &snapshot)
                            {
                                tracing::error!(
                                    action = "conversation.data.maintenance",
                                    task_id = %progress_task_id,
                                    error = %error,
                                    "推送对话数据维护进度失败"
                                );
                            }
                        }
                    };
                let cancellation = context.cancellation();
                if context.is_cancelled() {
                    return Err(AppError::Cancelled(
                        "conversation data maintenance cancelled".to_string(),
                    ));
                }
                tauri::async_runtime::block_on(async {
                    if let Some(params) = repair_params {
                        service
                            .conversations()
                            .repair_conversation_data_with_progress_and_cancellation(
                                params,
                                Some(&cancellation),
                                &mut on_progress,
                            )
                            .await
                    } else {
                        service
                            .conversations()
                            .audit_conversation_data_with_progress_and_cancellation(
                                audit_params,
                                Some(&cancellation),
                                &mut on_progress,
                            )
                            .await
                    }
                })
            }))
            .unwrap_or_else(|_| {
                Err(AppError::Process(
                    "conversation data maintenance task panicked".to_string(),
                ))
            });
            match task_background_tasks
                .finish_conversation_data_maintenance(&task_id_for_runtime, result)
            {
                Ok(snapshot) => {
                    let _ = task_app.emit("conversation-data-maintenance-task-updated", &snapshot);
                    Ok(Value::Null)
                }
                Err(error) => Err(error.into()),
            }
        }),
    );
    if let Err(error) = outcome {
        return Err(error.into());
    }
    Ok(snapshot)
}

#[tauri::command]
pub(crate) fn audit_conversation_data(
    app: AppHandle,
    state: State<'_, AppState>,
    params: ConversationDataAuditParams,
) -> RuntimeAppResult<ConversationDataMaintenanceTaskSnapshot> {
    start_conversation_data_maintenance_background(
        app,
        state.runtime.clone(),
        state.background_tasks.clone(),
        "audit",
        params,
        None,
    )
}

#[tauri::command]
pub(crate) fn repair_conversation_data(
    app: AppHandle,
    state: State<'_, AppState>,
    params: ConversationDataRepairParams,
) -> RuntimeAppResult<ConversationDataMaintenanceTaskSnapshot> {
    let audit_params = ConversationDataAuditParams {
        source_id: params.source_id.clone(),
        record_kind: params.record_kind.clone(),
        include_resolved: false,
    };
    start_conversation_data_maintenance_background(
        app,
        state.runtime.clone(),
        state.background_tasks.clone(),
        "repair",
        audit_params,
        Some(params),
    )
}

#[tauri::command]
pub(crate) fn get_conversation_data_maintenance_task(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Option<ConversationDataMaintenanceTaskSnapshot>> {
    let tenant_id = "default".to_string();
    state
        .background_tasks
        .conversation_data_maintenance_snapshot_for_tenant(&tenant_id)
}

#[tauri::command]
pub(crate) fn list_conversation_data_maintenance_tasks(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ConversationDataMaintenanceTaskSnapshot>> {
    let tenant_id = "default".to_string();
    state
        .background_tasks
        .conversation_data_maintenance_snapshots_for_tenant(&tenant_id)
}

#[tauri::command]
pub(crate) fn cancel_conversation_data_maintenance(
    state: State<'_, AppState>,
    params: BackgroundTaskGetParams,
) -> RuntimeAppResult<ConversationDataMaintenanceTaskSnapshot> {
    let tenant_id = "default".to_string();
    state
        .background_tasks
        .cancel_conversation_data_maintenance_for_tenant(&tenant_id, &params.task_id)
}

#[tauri::command]
pub(crate) async fn rollback_conversation_data(
    state: State<'_, AppState>,
    params: ConversationDataRollbackParams,
) -> RuntimeAppResult<Value> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .rollback_conversation_data(params)
        .await
}

#[tauri::command]
pub(crate) fn start_conversation_skill_backfill(
    state: State<'_, AppState>,
) -> RuntimeAppResult<String> {
    let handle = AppService::from_runtime(&state.runtime)
        .conversations()
        .start_conversation_skill_backfill_task()?;
    Ok(handle.task_id)
}
