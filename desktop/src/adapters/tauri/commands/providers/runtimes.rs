use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use agent_providers::ProviderRuntimeRecord;

/// Read-only projection of a shared provider runtime ledger row.
///
/// `source` distinguishes `system_path` vs `managed` ownership; `form`
/// distinguishes binary archive / npx / uvx / custom command. Together they drive
/// the UI "来源徽章" (system environment / app-managed / custom command).
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderRuntimeView {
    pub(crate) driver: String,
    pub(crate) source: String,
    pub(crate) form: Option<String>,
    pub(crate) binary_path: Option<String>,
    pub(crate) managed_dir: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) launch_args: Vec<String>,
    pub(crate) updated_at: String,
}

impl ProviderRuntimeView {
    pub(crate) fn from_record(record: ProviderRuntimeRecord) -> Self {
        Self {
            driver: record.driver.as_str().to_string(),
            source: record.source.as_str().to_string(),
            form: record.form.map(|form| form.as_str().to_string()),
            binary_path: record.binary_path,
            managed_dir: record.managed_dir,
            version: record.version,
            launch_args: record.launch_args,
            updated_at: record.updated_at.to_string(),
        }
    }
}

/// Lists the persisted runtime ledger (one row per driver family / custom command).
#[tauri::command]
pub(crate) async fn list_provider_runtimes(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ProviderRuntimeView>> {
    let service = state.provider_service.clone();
    let records = service
        .list_runtimes()
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(records
        .into_iter()
        .map(ProviderRuntimeView::from_record)
        .collect())
}
