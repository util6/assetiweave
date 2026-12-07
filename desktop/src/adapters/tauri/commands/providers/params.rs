//! Runtime detail-panel write surface: launch parameters, environment variables
//! and model preferences.
//!
//! Every command here is a *patch*: the service reads the existing instance,
//! mutates only the submitted fields and writes the row back. The panel never
//! sends a whole [`agent_providers::ProviderInstanceConfig`] back, which is what
//! would otherwise wipe `isolated_dir` / `account_identifier` / `credential_ref`.
//!
//! Reads stay cache-only (zero subprocesses); the control-plane doorbell
//! (`PRAGMA data_version`) refreshes the execution bridge after the write lands,
//! so no extra invalidation event is emitted from here (ADR-0017 / ADR-0024).

use agent_providers::{
    EnvVarInput, InstanceModelPreferences, ModelPreference, PortablePath, RuntimeParamsPatch,
};
use tauri::State;

use super::instances::{ProviderInstanceView, ProviderModelPreferenceView};
use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;

/// Params for `update_provider_instance_runtime_params`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateRuntimeParamsParams {
    pub(crate) instance_id: String,
    /// `None` clears the override so auto-detection / the managed binary applies.
    #[serde(default)]
    pub(crate) binary_override_path: Option<String>,
    #[serde(default)]
    pub(crate) launch_args: Vec<String>,
    #[serde(default)]
    pub(crate) default_model: Option<String>,
    /// Shallow merge into `driver_config`; `null` values delete keys.
    #[serde(default)]
    pub(crate) driver_config: Option<serde_json::Value>,
}

/// Result of a runtime-param write: the refreshed view plus an existence hint.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateRuntimeParamsResult {
    pub(crate) instance: ProviderInstanceView,
    /// `false` when the submitted override path does not exist yet (still saved).
    pub(crate) binary_path_exists: bool,
    /// Fully synthesized command preview (program + effective args), read-only.
    pub(crate) command_preview: Vec<String>,
}

/// One environment-variable row submitted by the panel.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EnvVarRowInput {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) value: String,
    #[serde(default)]
    pub(crate) sensitive: bool,
}

/// Params for `update_provider_instance_env_vars`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateEnvVarsParams {
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) vars: Vec<EnvVarRowInput>,
}

/// Params for `update_provider_instance_model_preferences`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateModelPreferencesParams {
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) models: Vec<ProviderModelPreferenceView>,
}

fn parse_instance_id(raw: &str) -> RuntimeAppResult<agent_providers::ProviderInstanceId> {
    agent_providers::ProviderInstanceId::parse(raw)
        .map_err(|error| AppError::Validation(error.to_string()))
}

async fn view_for(
    service: &agent_providers::ProviderService,
    record: agent_providers::ProviderInstanceRecord,
) -> RuntimeAppResult<ProviderInstanceView> {
    let prefs = service
        .model_preferences(&record.config.instance_id)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let names = service
        .sensitive_env_names(&record.config.instance_id)
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(ProviderInstanceView::from_record_with(
        record, &names, prefs,
    ))
}

/// Synthesizes the read-only command preview shown under the launch-args editor.
///
/// This mirrors what the engine will exec: a binary override (or the ledger path)
/// followed by the instance/ledger launch args and the driver's own arguments.
fn command_preview(view: &ProviderInstanceView) -> Vec<String> {
    let mut preview = Vec::new();
    if let Some(binary) = view
        .binary_override_path
        .as_deref()
        .filter(|path| !path.trim().is_empty())
    {
        preview.push(binary.to_string());
    }
    preview.extend(view.launch_args.iter().cloned());
    preview
}

#[tauri::command]
pub(crate) async fn update_provider_instance_runtime_params(
    state: State<'_, AppState>,
    params: UpdateRuntimeParamsParams,
) -> RuntimeAppResult<UpdateRuntimeParamsResult> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let binary_override_path = params
        .binary_override_path
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(|path| {
            PortablePath::parse(path).map_err(|error| AppError::Validation(error.to_string()))
        })
        .transpose()?;
    let default_model = params
        .default_model
        .map(|model| model.trim().to_string())
        .filter(|model| !model.is_empty());
    let outcome = service
        .set_instance_runtime_params(
            &instance_id,
            RuntimeParamsPatch {
                binary_override_path,
                launch_args: params.launch_args,
                default_model,
                driver_config_merge: params.driver_config,
            },
        )
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let view = view_for(&service, outcome.record).await?;
    let command_preview = command_preview(&view);
    Ok(UpdateRuntimeParamsResult {
        instance: view,
        binary_path_exists: outcome.binary_override_path_exists,
        command_preview,
    })
}

#[tauri::command]
pub(crate) async fn update_provider_instance_env_vars(
    state: State<'_, AppState>,
    params: UpdateEnvVarsParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let inputs = params
        .vars
        .into_iter()
        .map(|row| EnvVarInput {
            name: row.name,
            value: row.value,
            sensitive: row.sensitive,
        })
        .collect();
    let record = service
        .set_instance_env_vars(&instance_id, inputs)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    view_for(&service, record).await
}

#[tauri::command]
pub(crate) async fn update_provider_instance_model_preferences(
    state: State<'_, AppState>,
    params: UpdateModelPreferencesParams,
) -> RuntimeAppResult<InstanceModelPreferences> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let preferences = InstanceModelPreferences {
        models: params
            .models
            .into_iter()
            .map(|row| ModelPreference {
                slug: row.slug,
                favorite: row.favorite,
                hidden: row.hidden,
            })
            .collect(),
    };
    service
        .set_model_preferences(&instance_id, preferences)
        .await
        .map_err(|error| AppError::External(error.user_message()))
}

#[cfg(test)]
#[path = "params_tests.rs"]
mod tests;
