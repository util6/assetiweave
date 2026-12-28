use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::memory::*;
use asset_service::memory::{MemoryContextResult, MemoryProjectView, MemoryRebuildResult};

#[tauri::command]
pub(crate) async fn resolve_memory_context(
    state: State<'_, AppState>,
    params: MemoryContextResolveParams,
) -> RuntimeAppResult<MemoryContextResult> {
    AppService::from_runtime(&state.runtime)
        .memory()
        .resolve_memory_context(params)
        .await
}

#[tauri::command]
pub(crate) async fn get_memory_project(
    state: State<'_, AppState>,
    params: MemoryProjectGetParams,
) -> RuntimeAppResult<Option<MemoryProjectView>> {
    AppService::from_runtime(&state.runtime)
        .memory()
        .get_memory_project(params)
        .await
}

#[tauri::command]
pub(crate) async fn rebuild_memory_scope(
    state: State<'_, AppState>,
    params: MemoryScopeRebuildParams,
) -> RuntimeAppResult<MemoryRebuildResult> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .rebuild_memory_scope(params)
        .await
}
