use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use agent_providers::ProviderStatusSnapshot;

/// First-screen read: every instance's cached "installed + availability +
/// connection + models" snapshot in one call.
///
/// Pure cache hydration — no provider subprocess is spawned. This is what makes
/// passively opening the workspace a zero-process read.
#[tauri::command]
pub(crate) async fn list_provider_statuses(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ProviderStatusSnapshot>> {
    let service = state.provider_service.clone();
    service
        .list_status_snapshots()
        .await
        .map_err(|error| AppError::External(error.user_message()))
}
