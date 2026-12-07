use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use agent_providers::{ModelDescriptor, ProviderInstanceId, ProviderStatusSnapshot};

/// Params for `list_provider_models`. `refresh=false` (default) reads the cached
/// snapshot without spawning any provider process.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListProviderModelsParams {
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) refresh: Option<bool>,
}

/// One structured custom model row (slug + display name).
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CustomModelInput {
    #[serde(default)]
    pub(crate) slug: String,
    /// Display label; falls back to the slug when blank.
    #[serde(default)]
    pub(crate) display_name: Option<String>,
}

/// Params for `update_provider_instance_models`. `models` are the structured
/// custom supplements the user hand-added on top of the discovered/manifest
/// catalog. The display name is no longer assumed to equal the slug.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateProviderInstanceModelsParams {
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) models: Vec<CustomModelInput>,
}

fn parse_instance_id(raw: &str) -> RuntimeAppResult<ProviderInstanceId> {
    ProviderInstanceId::parse(raw).map_err(|error| AppError::Validation(error.to_string()))
}

/// Reads the merged model catalog for one instance strictly from cache (no subprocess).
///
/// Active re-discovery belongs exclusively to the two-stage `check_provider_runtime`
/// ADR-0017 pipeline; `refresh = true` is explicitly rejected here so callers cannot
/// smuggle blocking subprocess probes onto a read command.
#[tauri::command]
pub(crate) async fn list_provider_models(
    state: State<'_, AppState>,
    params: ListProviderModelsParams,
) -> RuntimeAppResult<Vec<ModelDescriptor>> {
    if params.refresh == Some(true) {
        return Err(AppError::Validation(
            "模型清单读取只走缓存；如需主动重探，请调用 check_provider_runtime".to_string(),
        ));
    }
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let snapshot = service
        .status_snapshot(&instance_id)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(snapshot.models)
}

/// Replaces the instance's custom supplement models and returns the hydrated
/// snapshot so the panel can reflect the change immediately.
#[tauri::command]
pub(crate) async fn update_provider_instance_models(
    state: State<'_, AppState>,
    params: UpdateProviderInstanceModelsParams,
) -> RuntimeAppResult<ProviderStatusSnapshot> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let supplements: Vec<ModelDescriptor> = params
        .models
        .into_iter()
        .filter_map(|row| {
            let slug = row.slug.trim();
            if slug.is_empty() {
                None
            } else {
                let name = row
                    .display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .unwrap_or(slug);
                Some(ModelDescriptor::simple(slug, name))
            }
        })
        .collect();
    service
        .update_instance_custom_models(&instance_id, supplements)
        .await
        .map_err(|error| AppError::External(error.user_message()))
}
