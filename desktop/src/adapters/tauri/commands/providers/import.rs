//! External account import and Coding Plan / gateway template commands.
//!
//! Every command here is a projection of the neutral `agent_providers` boundary:
//!
//! * `preview_account_import` / `apply_account_import` are **100% read-only** against the
//!   external source directory. The probe order is explicit path → environment override →
//!   `~/.cockpit_tools-data-root.json` → `~/.cockpit_tools` → `~/.antigravity_cockpit`.
//! * `list_gateway_templates` / `create_gateway_instance` expose the declarative registry. An
//!   API key submitted here lands in the instance's `0600` env blob and never in SQLite.
//!
//! No command spawns a vendor subprocess: an import dispatches the two-stage lightweight
//! handshake probe detached, so the UI is never blocked on a vendor process.

use agent_providers::account_import::{
    AccountImportItemStatus, AccountImportPreview, AccountImportReport, AccountImportSourceRoots,
};
use agent_providers::gateway_templates::{GatewayTemplate, BUILTIN_TEMPLATES};
use agent_providers::{DriverKind, ProviderInstanceId};
use tauri::State;

use super::instances::ProviderInstanceView;
use super::parse_instance_id;
use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;

/// One classified candidate in the import preview.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportItemView {
    pub(crate) instance_id: String,
    pub(crate) driver: String,
    pub(crate) source_kind: String,
    pub(crate) display_name: Option<String>,
    pub(crate) account_identifier: Option<String>,
    pub(crate) region: Option<String>,
    pub(crate) plan_label: Option<String>,
    pub(crate) source: String,
    /// `new` / `refreshable` / `already_up_to_date` / `conflict`.
    pub(crate) status: String,
    pub(crate) message: Option<String>,
}

/// An account this build refuses to import, and why.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportUnreadableView {
    pub(crate) source_kind: String,
    pub(crate) account_identifier: Option<String>,
    pub(crate) source: String,
    pub(crate) reason: String,
}

/// The whole preview, plus which probe step produced the data root.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportPreviewView {
    pub(crate) items: Vec<AccountImportItemView>,
    pub(crate) unreadable: Vec<AccountImportUnreadableView>,
    pub(crate) new_count: usize,
    pub(crate) refreshable_count: usize,
    pub(crate) already_up_to_date_count: usize,
    pub(crate) conflict_count: usize,
    pub(crate) root: Option<String>,
    pub(crate) root_origin: Option<String>,
}

/// What an apply did.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportReportView {
    pub(crate) imported: Vec<String>,
    pub(crate) refreshed: Vec<String>,
    pub(crate) probed: Vec<String>,
    pub(crate) skipped: usize,
    pub(crate) failed: Vec<(String, String)>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportParams {
    /// Manually chosen external data root; omitted means "run the full probe".
    #[serde(default)]
    pub(crate) path: Option<String>,
}

fn status_wire(status: AccountImportItemStatus) -> &'static str {
    match status {
        AccountImportItemStatus::New => "new",
        AccountImportItemStatus::Refreshable => "refreshable",
        AccountImportItemStatus::AlreadyUpToDate => "already_up_to_date",
        AccountImportItemStatus::Conflict => "conflict",
    }
}

fn preview_view(
    preview: AccountImportPreview,
    roots: &AccountImportSourceRoots,
) -> AccountImportPreviewView {
    AccountImportPreviewView {
        items: preview
            .items
            .into_iter()
            .map(|item| AccountImportItemView {
                instance_id: item.instance_id.to_string(),
                driver: item.driver.as_str().to_string(),
                source_kind: item.source_kind.as_str().to_string(),
                display_name: item.display_name,
                account_identifier: item.account_identifier,
                region: item.region,
                plan_label: item.plan_label,
                source: item.source,
                status: status_wire(item.status).to_string(),
                message: item.message,
            })
            .collect(),
        unreadable: preview
            .unreadable
            .into_iter()
            .map(|entry| AccountImportUnreadableView {
                source_kind: entry.source_kind.as_str().to_string(),
                account_identifier: entry.account_identifier,
                source: entry.source,
                reason: entry.reason,
            })
            .collect(),
        new_count: preview.new_count,
        refreshable_count: preview.refreshable_count,
        already_up_to_date_count: preview.already_up_to_date_count,
        conflict_count: preview.conflict_count,
        root: roots
            .shared
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        root_origin: roots.origin.map(|origin| origin.as_str().to_string()),
    }
}

fn roots_for(state: &AppState, path: Option<&str>) -> AccountImportSourceRoots {
    let explicit = path
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from);
    AccountImportSourceRoots::probe(&state.provider_service.anchors().home, explicit.as_deref())
}

/// Classifies every account the external store exposes, without writing anything.
#[tauri::command]
pub(crate) async fn preview_account_import(
    state: State<'_, AppState>,
    params: AccountImportParams,
) -> RuntimeAppResult<AccountImportPreviewView> {
    let roots = roots_for(&state, params.path.as_deref());
    let preview = state
        .provider_service
        .preview_account_import(&roots)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(preview_view(preview, &roots))
}

/// Applies the import and returns what it did.
#[tauri::command]
pub(crate) async fn apply_account_import(
    state: State<'_, AppState>,
    params: AccountImportParams,
) -> RuntimeAppResult<AccountImportReportView> {
    let roots = roots_for(&state, params.path.as_deref());
    let report: AccountImportReport = state
        .provider_service
        .apply_account_import_with_progress(&roots, None)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(AccountImportReportView {
        imported: report.imported.iter().map(ToString::to_string).collect(),
        refreshed: report.refreshed.iter().map(ToString::to_string).collect(),
        probed: report.probed.iter().map(ToString::to_string).collect(),
        skipped: report.skipped,
        failed: report
            .failed
            .into_iter()
            .map(|failure| (failure.instance_id.to_string(), failure.message))
            .collect(),
    })
}

/// One built-in Coding Plan / compatible-gateway template.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GatewayTemplateView {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) description: String,
    pub(crate) hosts: Vec<String>,
    pub(crate) base_url: String,
    pub(crate) default_models: Vec<String>,
    pub(crate) quota_protocol: String,
    pub(crate) wire_api: String,
    pub(crate) auth_env_key: String,
}

fn template_view(template: &GatewayTemplate) -> GatewayTemplateView {
    GatewayTemplateView {
        id: template.id.to_string(),
        label: template.label.to_string(),
        description: template.description.to_string(),
        hosts: template
            .hosts
            .iter()
            .map(|host| host.as_str().to_string())
            .collect(),
        base_url: template.base_url.to_string(),
        default_models: template
            .default_models
            .iter()
            .map(|model| (*model).to_string())
            .collect(),
        quota_protocol: template.quota_protocol.as_str().to_string(),
        wire_api: template.wire_api.as_str().to_string(),
        auth_env_key: template.auth_env_key.to_string(),
    }
}

/// Lists every template this build ships.
#[tauri::command]
pub(crate) async fn list_gateway_templates() -> RuntimeAppResult<Vec<GatewayTemplateView>> {
    Ok(BUILTIN_TEMPLATES.iter().map(template_view).collect())
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CreateGatewayInstanceParams {
    pub(crate) template_id: String,
    pub(crate) host: String,
    pub(crate) instance_id: String,
    #[serde(default)]
    pub(crate) display_name: Option<String>,
    #[serde(default)]
    pub(crate) base_url: Option<String>,
    pub(crate) api_key: String,
    #[serde(default)]
    pub(crate) default_model: Option<String>,
}

/// Creates one instance from a template. The key lands in the `0600` env blob only.
#[tauri::command]
pub(crate) async fn create_gateway_instance(
    state: State<'_, AppState>,
    params: CreateGatewayInstanceParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let instance_id: ProviderInstanceId = parse_instance_id(&params.instance_id)?;
    let host = DriverKind::parse(params.host.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let service = state.provider_service.clone();
    let record = service
        .create_gateway_instance(agent_providers::GatewayInstanceRequest {
            template_id: params.template_id,
            host,
            instance_id,
            display_name: params.display_name,
            base_url: params.base_url,
            api_key: params.api_key,
            default_model: params.default_model,
        })
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    super::accounts::view_for(&service, record).await
}
