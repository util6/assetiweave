use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use agent_providers::ProviderInstanceRecord;

/// Read-only projection of a provider instance for the transitional UI.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderInstanceView {
    pub(crate) instance_id: String,
    pub(crate) driver: String,
    pub(crate) display_name: Option<String>,
    pub(crate) enabled: bool,
}

impl ProviderInstanceView {
    fn from_record(record: ProviderInstanceRecord) -> Self {
        Self {
            instance_id: record.config.instance_id.as_str().to_string(),
            driver: record.config.driver.as_str().to_string(),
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
