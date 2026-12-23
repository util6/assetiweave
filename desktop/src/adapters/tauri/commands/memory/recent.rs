use asset_service::AppService;
use tauri::{Emitter, State};

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::memory::*;

#[tauri::command]
pub(crate) async fn get_memory_recent_snapshot(
    state: State<'_, AppState>,
    params: Option<MemoryRecentQueryParams>,
) -> RuntimeAppResult<asset_service::memory::RecentMemoryStateView> {
    AppService::from_runtime(&state.runtime)
        .memory()
        .query_recent_memory_snapshot(params.unwrap_or_default())
        .await
}

#[tauri::command]
pub(crate) async fn refresh_memory_recent_state(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    params: Option<MemoryRecentRefreshParams>,
) -> RuntimeAppResult<asset_service::memory::RecentMemoryStateView> {
    let result = AppService::from_runtime(&state.runtime)
        .memory()
        .refresh_memory_recent_state_view(params.unwrap_or_default())
        .await;
    if result.is_ok() {
        let _ = app.emit("memory-task-updated", ());
    }
    result
}

#[tauri::command]
pub(crate) async fn update_memory_node_status(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    params: MemoryNodeStatusUpdateParams,
) -> RuntimeAppResult<asset_service::memory::MemoryTreeNode> {
    let result = AppService::from_runtime(&state.runtime)
        .memory()
        .update_memory_node_status_for_ui(params)
        .await;
    if result.is_ok() {
        let _ = app.emit("memory-task-updated", ());
    }
    result
}

#[tauri::command]
pub(crate) async fn get_memory_project_state(
    state: State<'_, AppState>,
    params: MemoryProjectStateGetParams,
) -> RuntimeAppResult<Option<asset_service::memory::MemoryProjectStateView>> {
    AppService::from_runtime(&state.runtime)
        .memory()
        .get_memory_project_state_view(&params.project_slug)
        .await
}

#[tauri::command]
pub(crate) async fn duplicate_memory_generation_skill(
    state: State<'_, AppState>,
) -> RuntimeAppResult<asset_service::skills::CatalogAsset> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .duplicate_generation_skill_to_library()
        .await
}

#[tauri::command]
pub(crate) async fn reset_memory_generation_skill_to_default(
    state: State<'_, AppState>,
) -> RuntimeAppResult<()> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .reset_generation_skill_to_default()
        .await
}
