use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::conversations::{
    ConversationSessionExportParams, ConversationSessionGetParams, ConversationSessionListParams,
    ConversationSessionOutlineParams, ConversationSkillInvocationOverviewParams,
    ConversationSkillInvocationSessionsParams,
};

#[tauri::command]
pub(crate) async fn list_conversation_sessions(
    state: State<'_, AppState>,
    params: ConversationSessionListParams,
) -> RuntimeAppResult<Vec<asset_service::conversations::ConversationSessionListItem>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_conversation_sessions(params)
        .await
}

#[tauri::command]
pub(crate) async fn get_conversation_session(
    state: State<'_, AppState>,
    params: ConversationSessionGetParams,
) -> RuntimeAppResult<asset_service::conversations::ConversationSessionDetail> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .get_conversation_session(params)
        .await
}

#[tauri::command]
pub(crate) async fn get_conversation_session_outline(
    state: State<'_, AppState>,
    params: ConversationSessionOutlineParams,
) -> RuntimeAppResult<asset_service::conversations::ConversationOutline> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .get_conversation_session_outline(params)
        .await
}

#[tauri::command]
pub(crate) async fn export_conversation_session(
    state: State<'_, AppState>,
    params: ConversationSessionExportParams,
) -> RuntimeAppResult<serde_json::Value> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .export_conversation_session(params)
        .await
}

#[tauri::command]
pub(crate) async fn list_web_record_sessions(
    state: State<'_, AppState>,
    params: ConversationSessionListParams,
) -> RuntimeAppResult<Vec<asset_service::conversations::ConversationSessionListItem>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_web_record_sessions(params)
        .await
}

#[tauri::command]
pub(crate) async fn get_web_record_session(
    state: State<'_, AppState>,
    params: ConversationSessionGetParams,
) -> RuntimeAppResult<asset_service::conversations::ConversationSessionDetail> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .get_web_record_session(params)
        .await
}

#[tauri::command]
pub(crate) async fn export_web_record_session(
    state: State<'_, AppState>,
    params: ConversationSessionExportParams,
) -> RuntimeAppResult<serde_json::Value> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .export_web_record_session(params)
        .await
}

#[tauri::command]
pub(crate) async fn replay_conversation_session_projection(
    state: State<'_, AppState>,
    session_id: String,
) -> RuntimeAppResult<asset_service::conversations::ConversationSessionDetail> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .replay_conversation_session_projection(&session_id)
        .await
}

#[tauri::command]
pub(crate) async fn list_conversation_skill_invocation_overview(
    state: State<'_, AppState>,
    params: ConversationSkillInvocationOverviewParams,
) -> RuntimeAppResult<asset_service::conversations::ConversationSkillInvocationOverview> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_conversation_skill_invocation_overview(params)
        .await
}

#[tauri::command]
pub(crate) async fn list_conversation_skill_invocation_sessions(
    state: State<'_, AppState>,
    params: ConversationSkillInvocationSessionsParams,
) -> RuntimeAppResult<Vec<asset_service::conversations::ConversationSkillInvocationSessionHit>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_conversation_skill_invocation_sessions(params)
        .await
}
