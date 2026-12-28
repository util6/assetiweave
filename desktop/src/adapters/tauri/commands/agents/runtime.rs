use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::agents::{
    AgentConnectionCheckRequest, AgentConnectionResult, AgentModelsRequest, AgentModelsResult,
};

#[tauri::command]
pub(crate) async fn check_agent_connection(
    state: State<'_, AppState>,
    params: AgentConnectionCheckRequest,
) -> RuntimeAppResult<AgentConnectionResult> {
    AppService::from_runtime(&state.runtime)
        .check_agent_connection(params)
        .await
}

#[tauri::command]
pub(crate) async fn list_agent_models(
    state: State<'_, AppState>,
    params: AgentModelsRequest,
) -> RuntimeAppResult<AgentModelsResult> {
    AppService::from_runtime(&state.runtime)
        .list_agent_models(params)
        .await
}

#[tauri::command]
pub(crate) async fn cancel_agent_model_probe(
    state: State<'_, AppState>,
    agent_id: String,
) -> RuntimeAppResult<()> {
    AppService::from_runtime(&state.runtime)
        .cancel_agent_model_probe(agent_id)
        .await
}

#[tauri::command]
pub(crate) fn agent_session_get(
    state: State<'_, AppState>,
    params: asset_service::agents::AgentSessionGetParams,
) -> RuntimeAppResult<asset_service::agents::AgentSessionGetResult> {
    let service = AppService::from_runtime(&state.runtime);
    service.get_agent_session(params)
}
