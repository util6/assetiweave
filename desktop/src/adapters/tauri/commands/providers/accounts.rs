//! Multi-instance account lifecycle: create, account-asset patch and delete.
//!
//! These are the write commands the provider workspace needs to manage *more than one account
//! per engine*. They are deliberately narrow:
//!
//! * `create_provider_instance` takes the identity and layout fields only — a credential is never
//!   submitted from the UI, it arrives through sign-in or the external account importer.
//! * `update_provider_instance` is a **patch**: the service reads the existing row, applies only
//!   the submitted fields and writes it back. The panel never sends a whole
//!   [`ProviderInstanceConfig`](agent_providers::ProviderInstanceConfig), which is what would
//!   otherwise wipe `credential_ref` and the driver-owned launch fields.
//! * `delete_provider_instance` surfaces the control plane's native-primary protection as a
//!   validation error rather than a generic failure, so the UI can offer "disable instead".
//!
//! Reads stay cache-only and no command here spawns a subprocess (ADR-0017 / ADR-0024).

use agent_providers::{
    DriverKind, PortablePath, ProviderInstanceConfig, ProviderInstanceRecord, StorageLayout,
};
use tauri::State;

use super::instances::ProviderInstanceView;
use super::parse_instance_id;
use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_core::contracts::*;

/// Optional text field: trims, and treats blank as "not set".
fn clean_text(raw: Option<String>) -> Option<String> {
    raw.map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn clean_path(raw: Option<String>) -> RuntimeAppResult<Option<PortablePath>> {
    clean_text(raw)
        .map(|value| {
            PortablePath::parse(&value).map_err(|error| AppError::Validation(error.to_string()))
        })
        .transpose()
}

fn parse_layout(raw: &str) -> RuntimeAppResult<StorageLayout> {
    StorageLayout::parse(raw.trim()).ok_or_else(|| {
        AppError::Validation(format!(
            "unknown storage layout '{raw}'; expected native_primary, auth_overlay or isolated_data"
        ))
    })
}

pub(super) async fn view_for(
    service: &agent_providers::ProviderService,
    record: ProviderInstanceRecord,
) -> RuntimeAppResult<ProviderInstanceView> {
    let preferences = service
        .model_preferences(&record.config.instance_id)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let secret_names = service
        .sensitive_env_names(&record.config.instance_id)
        .map_err(|error| AppError::External(error.user_message()))?;
    let default_id = service
        .resolve_driver_default_instance_id(&record.config.driver)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let is_default_for_driver = default_id.as_ref() == Some(&record.config.instance_id);
    Ok(ProviderInstanceView::from_record_with_default(
        record,
        &secret_names,
        preferences,
        is_default_for_driver,
    ))
}

/// Params for `create_provider_instance`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateProviderInstanceParams {
    pub(crate) instance_id: String,
    pub(crate) driver: String,
    /// `native_primary` | `auth_overlay` | `isolated_data`.
    pub(crate) storage_layout: String,
    #[serde(default)]
    pub(crate) display_name: Option<String>,
    #[serde(default)]
    pub(crate) auth_method: Option<String>,
    #[serde(default)]
    pub(crate) account_identifier: Option<String>,
    #[serde(default)]
    pub(crate) accent_color: Option<String>,
    #[serde(default)]
    pub(crate) isolated_dir: Option<String>,
    #[serde(default)]
    pub(crate) shared_home_dir: Option<String>,
    #[serde(default)]
    pub(crate) role_notes: Option<String>,
    #[serde(default)]
    pub(crate) gateway_template_id: Option<String>,
    #[serde(default)]
    pub(crate) region: Option<String>,
    #[serde(default)]
    pub(crate) plan_label: Option<String>,
}

/// Creates a managed provider instance.
///
/// The storage layout is required rather than defaulted: a silently-defaulted layout is exactly
/// how an imported account ends up with a directory policy nobody chose.
#[tauri::command]
pub(crate) async fn create_provider_instance(
    state: State<'_, AppState>,
    params: CreateProviderInstanceParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let driver = DriverKind::parse(params.driver.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let storage_layout = parse_layout(&params.storage_layout)?;

    let mut config = ProviderInstanceConfig::new(instance_id, driver);
    config.storage_layout = storage_layout;
    config.display_name = clean_text(params.display_name);
    config.auth_method = clean_text(params.auth_method);
    config.account_identifier = clean_text(params.account_identifier);
    config.accent_color = clean_text(params.accent_color);
    config.isolated_dir = clean_path(params.isolated_dir)?;
    config.shared_home_dir = clean_path(params.shared_home_dir)?;
    config.role_notes = clean_text(params.role_notes);
    config.gateway_template_id = clean_text(params.gateway_template_id);
    config.region = clean_text(params.region);
    if params.plan_label.is_some() {
        agent_providers::apply_manual_plan_label(&mut config, params.plan_label.as_deref());
    }

    let record = service
        .create_instance(config, None)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    view_for(&service, record).await
}

/// Params for `create_direct_http_instance`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateDirectHttpInstanceParams {
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) display_name: Option<String>,
    #[serde(default)]
    pub(crate) base_url: Option<String>,
    /// `openai_chat` (default) | `openai_responses`.
    #[serde(default)]
    pub(crate) wire_api: Option<String>,
    #[serde(default)]
    pub(crate) api_key: Option<String>,
    #[serde(default)]
    pub(crate) default_model: Option<String>,
}

/// Creates a first-class OpenAI-family Direct HTTP API instance.
///
/// The API key is written exclusively to the `0600` `<instance>.env.json` file and never enters
/// `control_plane.sqlite`.
#[tauri::command]
pub(crate) async fn create_direct_http_instance(
    state: State<'_, AppState>,
    params: CreateDirectHttpInstanceParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let wire_api = match clean_text(params.wire_api).as_deref() {
        None | Some("openai_chat") => agent_providers::InferenceWireApi::OpenAiChatCompletions,
        Some("openai_responses") => agent_providers::InferenceWireApi::OpenAiResponses,
        Some(other) => {
            return Err(AppError::Validation(format!(
                "unknown wireApi '{other}'; expected openai_chat or openai_responses"
            )));
        }
    };
    let record = service
        .create_direct_http_instance(agent_providers::DirectHttpInstanceRequest {
            instance_id,
            display_name: params.display_name,
            base_url: params.base_url,
            wire_api,
            api_key: params.api_key,
            default_model: params.default_model,
        })
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    view_for(&service, record).await
}

/// Params for `update_provider_instance`.
///
/// Every field is optional; an absent field leaves the stored value untouched.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateProviderInstanceParams {
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) display_name: Option<String>,
    #[serde(default)]
    pub(crate) storage_layout: Option<String>,
    #[serde(default)]
    pub(crate) auth_method: Option<String>,
    #[serde(default)]
    pub(crate) account_identifier: Option<String>,
    #[serde(default)]
    pub(crate) accent_color: Option<String>,
    #[serde(default)]
    pub(crate) isolated_dir: Option<String>,
    #[serde(default)]
    pub(crate) shared_home_dir: Option<String>,
    #[serde(default)]
    pub(crate) role_notes: Option<String>,
    #[serde(default)]
    pub(crate) gateway_template_id: Option<String>,
    #[serde(default)]
    pub(crate) region: Option<String>,
    #[serde(default)]
    pub(crate) plan_label: Option<String>,
}

/// Patches one instance's account-asset fields.
#[tauri::command]
pub(crate) async fn update_provider_instance(
    state: State<'_, AppState>,
    params: UpdateProviderInstanceParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    let existing = service
        .get_instance(&instance_id)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;

    let mut config = existing.config;
    if let Some(raw) = params.storage_layout.as_deref() {
        config.storage_layout = parse_layout(raw)?;
    }
    if params.display_name.is_some() {
        config.display_name = clean_text(params.display_name);
    }
    if params.auth_method.is_some() {
        config.auth_method = clean_text(params.auth_method);
    }
    if params.account_identifier.is_some() {
        config.account_identifier = clean_text(params.account_identifier);
    }
    if params.accent_color.is_some() {
        config.accent_color = clean_text(params.accent_color);
    }
    if params.isolated_dir.is_some() {
        config.isolated_dir = clean_path(params.isolated_dir)?;
    }
    if params.shared_home_dir.is_some() {
        config.shared_home_dir = clean_path(params.shared_home_dir)?;
    }
    if params.role_notes.is_some() {
        config.role_notes = clean_text(params.role_notes);
    }
    if params.gateway_template_id.is_some() {
        config.gateway_template_id = clean_text(params.gateway_template_id);
    }
    if params.region.is_some() {
        config.region = clean_text(params.region);
    }
    if params.plan_label.is_some() {
        agent_providers::apply_manual_plan_label(&mut config, params.plan_label.as_deref());
    }

    // `None` for the credential preserves the stored `credential_ref`.
    let record = service
        .update_instance(config, None)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    view_for(&service, record).await
}

/// Params for `delete_provider_instance`.
#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeleteProviderInstanceParams {
    pub(crate) instance_id: String,
}

/// Physically deletes a managed instance together with its stored credentials.
///
/// A native-primary instance is this machine's own slot for its engine and is refused by the
/// control plane; the error surfaces as a validation failure so the UI can offer "disable".
#[tauri::command]
pub(crate) async fn delete_provider_instance(
    state: State<'_, AppState>,
    params: DeleteProviderInstanceParams,
) -> RuntimeAppResult<()> {
    let service = state.provider_service.clone();
    let instance_id = parse_instance_id(&params.instance_id)?;
    service
        .delete_instance(&instance_id)
        .await
        .map_err(|error| match error {
            agent_providers::ProviderServiceError::NativePrimaryProtected { .. } => {
                AppError::Validation(error.user_message())
            }
            other => AppError::External(other.user_message()),
        })
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
