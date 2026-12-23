use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::conversations::ConversationAdapter;
use asset_service::conversations::{
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ExternalAdapterRegisterParams, ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult, ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams, ExternalAdapterValidationResult,
};
use asset_service::conversations::{
    ConversationAdapterToggleParams, ConversationAdapterUnregisterParams,
};

#[tauri::command]
pub(crate) async fn list_conversation_adapters(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ConversationAdapter>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_conversation_adapters()
        .await
}

#[tauri::command]
pub(crate) fn scaffold_conversation_adapter(
    state: State<'_, AppState>,
    params: ExternalAdapterScaffoldParams,
) -> RuntimeAppResult<ExternalAdapterScaffoldResult> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .scaffold_conversation_adapter(params)
}

#[tauri::command]
pub(crate) fn validate_conversation_adapter(
    state: State<'_, AppState>,
    params: ExternalAdapterValidateParams,
) -> RuntimeAppResult<ExternalAdapterValidationResult> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .validate_conversation_adapter(params)
}

#[tauri::command]
pub(crate) async fn list_conversation_adapter_runtime_statuses(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ConversationAdapterRuntimeStatus>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_conversation_adapter_runtime_statuses()
        .await
}

#[tauri::command]
pub(crate) async fn register_conversation_adapter(
    state: State<'_, AppState>,
    params: ExternalAdapterRegisterParams,
) -> RuntimeAppResult<serde_json::Value> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .register_conversation_adapter(params)
        .await
}

#[tauri::command]
pub(crate) async fn unregister_conversation_adapter(
    state: State<'_, AppState>,
    params: ConversationAdapterUnregisterParams,
) -> RuntimeAppResult<serde_json::Value> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .unregister_conversation_adapter(params)
        .await
}

#[tauri::command]
pub(crate) async fn enable_conversation_adapter(
    state: State<'_, AppState>,
    params: ConversationAdapterToggleParams,
) -> RuntimeAppResult<asset_service::conversations::ConversationAdapterEnablement> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .set_conversation_adapter_enabled(&params.adapter_id, true)
        .await
}

#[tauri::command]
pub(crate) async fn disable_conversation_adapter(
    state: State<'_, AppState>,
    params: ConversationAdapterToggleParams,
) -> RuntimeAppResult<asset_service::conversations::ConversationAdapterEnablement> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .set_conversation_adapter_enabled(&params.adapter_id, false)
        .await
}

#[tauri::command]
pub(crate) async fn try_run_conversation_adapter(
    state: State<'_, AppState>,
    params: ExternalAdapterTryRunParams,
) -> RuntimeAppResult<ExternalAdapterRunResult> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .try_run_conversation_adapter(params)
        .await
}

#[tauri::command]
pub(crate) async fn project_conversation_command_parts(
    state: State<'_, AppState>,
    params: ConversationCommandProjectionParams,
) -> RuntimeAppResult<Vec<ConversationCommandProjection>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .project_conversation_command_parts(params)
        .await
}
