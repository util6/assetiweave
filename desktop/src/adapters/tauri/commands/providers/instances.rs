use std::collections::BTreeSet;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use agent_providers::{
    acp_market::effective_runtime_driver, DriverKind, InstanceModelPreferences, ModelPreference,
    ProviderEnvVar, ProviderInstanceId, ProviderInstanceRecord, ProviderStatusSnapshot,
};

/// Desensitized environment-variable row exposed to the UI.
///
/// A sensitive row always carries an empty `value`; `has_secret` tells the panel
/// whether a value is stored so it can render dots instead of an empty field.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderEnvVarView {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) sensitive: bool,
    pub(crate) has_secret: bool,
}

impl ProviderEnvVarView {
    fn from_env_var(var: &ProviderEnvVar, secret_names: &BTreeSet<String>) -> Self {
        let has_secret = var.sensitive
            && (secret_names.contains(&var.name)
                || var
                    .secret_ref
                    .as_deref()
                    .is_some_and(|reference| secret_names.contains(reference)));
        Self {
            name: var.name.clone(),
            // Never hand a sensitive plaintext back to the UI, not even when it
            // happens to be present on the row (engine-side decrypted copies).
            value: if var.sensitive {
                String::new()
            } else {
                var.value.clone()
            },
            sensitive: var.sensitive,
            has_secret,
        }
    }
}

/// Model preference row (favorite / hidden) exposed to the UI.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderModelPreferenceView {
    pub(crate) slug: String,
    #[serde(default)]
    pub(crate) favorite: bool,
    #[serde(default)]
    pub(crate) hidden: bool,
}

/// Read-only projection of a provider instance for the runtime workspace.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProviderInstanceView {
    pub(crate) instance_id: String,
    pub(crate) driver: String,
    pub(crate) runtime_driver: String,
    pub(crate) display_name: Option<String>,
    pub(crate) enabled: bool,
    /// Which directory policy this instance runs under (`native_primary` / `auth_overlay` /
    /// `isolated_data`). The workspace cannot render a multi-account list without it.
    pub(crate) storage_layout: String,
    pub(crate) auth_method: Option<String>,
    pub(crate) account_identifier: Option<String>,
    pub(crate) accent_color: Option<String>,
    /// Managed data / credential root as an ADR-0020 portable anchor.
    pub(crate) isolated_dir: Option<String>,
    /// Vendor home this instance reads shared state from, as a portable anchor.
    pub(crate) shared_home_dir: Option<String>,
    pub(crate) role_notes: Option<String>,
    pub(crate) gateway_template_id: Option<String>,
    pub(crate) import_source: Option<String>,
    pub(crate) region: Option<String>,
    pub(crate) plan_label: Option<String>,
    pub(crate) plan_label_source: Option<String>,
    pub(crate) is_default_for_driver: bool,
    pub(crate) binary_override_path: Option<String>,
    pub(crate) launch_args: Vec<String>,
    pub(crate) default_model: Option<String>,
    pub(crate) driver_config: Option<serde_json::Value>,
    pub(crate) env_vars: Vec<ProviderEnvVarView>,
    pub(crate) model_preferences: Vec<ProviderModelPreferenceView>,
}

impl ProviderInstanceView {
    /// Builds a view for callers that have no preference/secret context yet
    /// (e.g. the "register custom runtime" response).
    pub(crate) fn from_record(record: ProviderInstanceRecord) -> Self {
        Self::from_record_with(
            record,
            &BTreeSet::new(),
            InstanceModelPreferences::default(),
        )
    }

    pub(crate) fn from_record_with(
        record: ProviderInstanceRecord,
        secret_names: &BTreeSet<String>,
        preferences: InstanceModelPreferences,
    ) -> Self {
        Self::from_record_with_default(record, secret_names, preferences, false)
    }

    pub(crate) fn from_record_with_default(
        record: ProviderInstanceRecord,
        secret_names: &BTreeSet<String>,
        preferences: InstanceModelPreferences,
        is_default_for_driver: bool,
    ) -> Self {
        let runtime_driver = effective_runtime_driver(&record.config)
            .as_str()
            .to_string();
        Self {
            instance_id: record.config.instance_id.as_str().to_string(),
            driver: record.config.driver.as_str().to_string(),
            runtime_driver,
            display_name: record.config.display_name.clone(),
            enabled: record.config.enabled,
            storage_layout: record.config.storage_layout.as_str().to_string(),
            auth_method: record.config.auth_method.clone(),
            account_identifier: record.config.account_identifier.clone(),
            accent_color: record.config.accent_color.clone(),
            isolated_dir: record
                .config
                .isolated_dir
                .as_ref()
                .map(|path| path.as_str().to_string()),
            shared_home_dir: record
                .config
                .shared_home_dir
                .as_ref()
                .map(|path| path.as_str().to_string()),
            role_notes: record.config.role_notes.clone(),
            gateway_template_id: record.config.gateway_template_id.clone(),
            import_source: record.config.import_source.clone(),
            region: record.config.region.clone(),
            plan_label: record.config.plan_label.clone(),
            plan_label_source: record.config.plan_label_source.clone(),
            is_default_for_driver,
            binary_override_path: record
                .config
                .binary_override_path
                .as_ref()
                .map(|path| path.as_str().to_string()),
            launch_args: record.config.launch_args.clone(),
            default_model: record.config.default_model.clone(),
            driver_config: record.config.driver_config.clone(),
            env_vars: record
                .config
                .env_overrides
                .iter()
                .map(|var| ProviderEnvVarView::from_env_var(var, secret_names))
                .collect(),
            model_preferences: preferences
                .models
                .iter()
                .map(|entry: &ModelPreference| ProviderModelPreferenceView {
                    slug: entry.slug.clone(),
                    favorite: entry.favorite,
                    hidden: entry.hidden,
                })
                .collect(),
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
    let defaults = service
        .list_resolved_driver_defaults()
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let mut views = Vec::with_capacity(instances.len());
    for record in instances {
        let preferences = service
            .model_preferences(&record.config.instance_id)
            .await
            .map_err(|error| AppError::External(error.user_message()))?;
        let secret_names = service
            .sensitive_env_names(&record.config.instance_id)
            .map_err(|error| AppError::External(error.user_message()))?;
        let is_default_for_driver =
            defaults.get(&record.config.driver) == Some(&record.config.instance_id);
        views.push(ProviderInstanceView::from_record_with_default(
            record,
            &secret_names,
            preferences,
            is_default_for_driver,
        ));
    }
    Ok(views)
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetDriverDefaultInstanceParams {
    pub(crate) driver: String,
    pub(crate) instance_id: String,
}

#[tauri::command]
pub(crate) async fn set_driver_default_instance(
    state: State<'_, AppState>,
    params: SetDriverDefaultInstanceParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let service = state.provider_service.clone();
    let driver = DriverKind::parse(params.driver.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let instance_id = ProviderInstanceId::parse(&params.instance_id)
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let record = service
        .set_driver_default_instance(&driver, &instance_id)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    super::accounts::view_for(&service, record).await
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
