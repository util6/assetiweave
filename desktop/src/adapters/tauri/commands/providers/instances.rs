use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use agent_providers::{
    acp_market::effective_runtime_driver, ProviderInstanceId, ProviderInstanceRecord,
    ProviderStatusSnapshot,
};

/// Read-only projection of a provider instance for the transitional UI.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderInstanceView {
    pub(crate) instance_id: String,
    pub(crate) driver: String,
    pub(crate) runtime_driver: String,
    pub(crate) display_name: Option<String>,
    pub(crate) enabled: bool,
}

impl ProviderInstanceView {
    pub(crate) fn from_record(record: ProviderInstanceRecord) -> Self {
        let runtime_driver = effective_runtime_driver(&record.config)
            .as_str()
            .to_string();
        Self {
            instance_id: record.config.instance_id.as_str().to_string(),
            driver: record.config.driver.as_str().to_string(),
            runtime_driver,
            display_name: record.config.display_name.clone(),
            enabled: record.config.enabled,
        }
    }
}

#[tauri::command]
pub(crate) async fn list_provider_instances(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ProviderInstanceView>> {
    let service = state.provider_service.clone();
    let instances = service
        .list_instances()
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(instances
        .into_iter()
        .map(ProviderInstanceView::from_record)
        .collect())
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetProviderInstanceEnabledParams {
    pub(crate) instance_id: String,
    pub(crate) enabled: bool,
}

/// Toggles an instance's enabled flag and returns the rehydrated status snapshot
/// so the workspace list reflects the new enablement without a refetch.
#[tauri::command]
pub(crate) async fn set_provider_instance_enabled(
    state: State<'_, AppState>,
    params: SetProviderInstanceEnabledParams,
) -> RuntimeAppResult<ProviderStatusSnapshot> {
    let service = state.provider_service.clone();
    let instance_id = ProviderInstanceId::parse(&params.instance_id)
        .map_err(|error| AppError::Validation(error.to_string()))?;
    service
        .set_instance_enabled(&instance_id, params.enabled)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    service
        .status_snapshot(&instance_id)
        .await
        .map_err(|error| AppError::External(error.user_message()))
}
