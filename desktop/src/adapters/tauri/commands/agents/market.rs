use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use agent_engine::domain::AgentCatalogEntry;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_core::contracts::*;

#[tauri::command]
pub(crate) async fn list_agent_catalog(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<AgentCatalogEntry>> {
    let runtime = state.runtime.clone();
    tauri::async_runtime::spawn_blocking(move || {
        AppService::from_runtime(&runtime).list_agent_catalog()
    })
    .await
    .map_err(|error| AppError::External(error.to_string()))?
}
