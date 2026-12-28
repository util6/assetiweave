use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::memory::*;

#[tauri::command]
pub(crate) async fn search_memory_recall(
    state: State<'_, AppState>,
    params: MemoryRecallSearchParams,
) -> RuntimeAppResult<asset_service::memory::MemoryRecallSearchResult> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .search_memory_recall(params)
        .await
}

#[tauri::command]
pub(crate) async fn create_memory_recall_session(
    state: State<'_, AppState>,
    params: MemoryRecallSessionCreateParams,
) -> RuntimeAppResult<asset_service::memory::MemoryRecallSession> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .create_memory_recall_session(params)
        .await
}

#[tauri::command]
pub(crate) async fn get_memory_recall_session(
    state: State<'_, AppState>,
    params: MemoryRecallSessionGetParams,
) -> RuntimeAppResult<asset_service::memory::MemoryRecallSession> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .get_memory_recall_session(params)
        .await
}

#[tauri::command]
pub(crate) async fn send_memory_recall_turn(
    state: State<'_, AppState>,
    params: MemoryRecallTurnSendParams,
) -> RuntimeAppResult<asset_service::memory::MemoryRecallSession> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .send_memory_recall_turn(params)
        .await
}

#[tauri::command]
pub(crate) async fn cancel_memory_recall_turn(
    state: State<'_, AppState>,
    params: MemoryRecallTurnCancelParams,
) -> RuntimeAppResult<asset_service::memory::MemoryRecallSession> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .cancel_memory_recall_turn(params)
        .await
}
