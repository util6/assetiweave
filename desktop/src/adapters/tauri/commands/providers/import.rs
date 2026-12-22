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
//! No command spawns a vendor subprocess inline: the two-stage lightweight handshake probe for
//! freshly imported instances is dispatched as an ADR-0017 pipeline task with compile-time
//! `stages::*` constants and RAII stage guards, so the UI is never blocked on a vendor process
//! and the task centre shows real progress.

use asset_service::AppService;
use agent_providers::account_import::{
    AccountImportItemStatus, AccountImportPreview, AccountImportReport, AccountImportRoot,
};
use agent_providers::gateway_templates::{GatewayTemplate, BUILTIN_TEMPLATES};
use agent_providers::{DriverKind, ProviderInstanceId};
use tauri::State;

use super::instances::ProviderInstanceView;
use super::parse_instance_id;
use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, InfraError, PipelineDescriptor, TaskKind, TaskOutput,
    TaskSpec,
};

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
    pub(crate) adapter_id: String,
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

/// One registered import source and what its probe found on this machine.
#[derive(Clone, Debug, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportAdapterView {
    pub(crate) adapter_id: String,
    pub(crate) display_name: String,
    pub(crate) summary: String,
    pub(crate) supported_drivers: Vec<String>,
    pub(crate) read_only: bool,
    pub(crate) quota_observations: bool,
    pub(crate) totp_entries: bool,
    pub(crate) detected: bool,
    pub(crate) root: Option<String>,
    pub(crate) root_origin: Option<String>,
    pub(crate) detail: String,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountImportParams {
    /// Which registered import source to read. Required: a preview that guessed the source
    /// would show the user accounts from a store they did not choose.
    pub(crate) adapter_id: String,
    /// Manually chosen external data root; omitted means "run the adapter's full probe".
    #[serde(default)]
    pub(crate) path: Option<String>,
    /// Candidate instance ids the user ticked. `None` imports every actionable candidate.
    #[serde(default)]
    pub(crate) selected_instance_ids: Option<Vec<String>>,
    /// Whether the host should dispatch the two-stage probe for freshly imported instances.
    ///
    /// Defaults to `false`: a bulk import that immediately spawns a vendor subprocess per
    /// account is both slow and a good way to trip upstream rate limiting.
    #[serde(default)]
    pub(crate) auto_probe: bool,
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
    adapter_id: &str,
    preview: AccountImportPreview,
    root: &AccountImportRoot,
) -> AccountImportPreviewView {
    AccountImportPreviewView {
        adapter_id: adapter_id.to_string(),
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
        root: root
            .root
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
        root_origin: root.origin.clone(),
    }
}

/// Rejects a blank `adapter_id` before it can reach the registry.
///
/// An empty id is a UI bug, not a request for a default: answering it with the first
/// registered source would import accounts from a store the user never picked.
fn require_adapter_id(raw: &str) -> RuntimeAppResult<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(
            "adapterId is required to import external accounts".to_string(),
        ));
    }
    Ok(trimmed)
}

fn explicit_path(path: Option<&str>) -> Option<std::path::PathBuf> {
    path.map(str::trim)
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
}

/// Lists every registered import source and its probe state on this machine.
#[tauri::command]
pub(crate) fn list_account_import_adapters(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<AccountImportAdapterView>> {
    Ok(state
        .provider_service
        .list_import_adapters()
        .into_iter()
        .map(|status| AccountImportAdapterView {
            adapter_id: status.descriptor.adapter_id.to_string(),
            display_name: status.descriptor.display_name.to_string(),
            summary: status.descriptor.summary.to_string(),
            supported_drivers: status
                .descriptor
                .supported_drivers
                .iter()
                .map(|driver| driver.as_str().to_string())
                .collect(),
            read_only: status.descriptor.capabilities.read_only,
            quota_observations: status.descriptor.capabilities.quota_observations,
            totp_entries: status.descriptor.capabilities.totp_entries,
            detected: status.detected,
            root: status.root,
            root_origin: status.root_origin,
            detail: status.detail,
        })
        .collect())
}

/// Classifies every account one import source exposes, without writing anything.
#[tauri::command]
pub(crate) async fn preview_account_import(
    state: State<'_, AppState>,
    params: AccountImportParams,
) -> RuntimeAppResult<AccountImportPreviewView> {
    let adapter_id = require_adapter_id(&params.adapter_id)?;
    let path = explicit_path(params.path.as_deref());
    // The preview returns the root it actually discovered through; probing again here would
    // let the displayed root and the discovered accounts disagree.
    let (root, preview) = state
        .provider_service
        .preview_account_import(adapter_id, path.as_deref())
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    Ok(preview_view(adapter_id, preview, &root))
}

/// Dispatches the two-stage lightweight handshake probe for freshly imported instances.
///
/// Stage one is the passive probe (no session may start); stage two is the zero-session
/// `initialize` handshake that fills identity, plan and capability truth into the control-plane
/// cache. Both stages are compile-time `stages::*` constants entered through RAII guards, so the
/// task centre shows real progress instead of an opaque background job.
fn dispatch_import_probe_task(state: &AppState, instances: Vec<ProviderInstanceId>) {
    if instances.is_empty() {
        return;
    }
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);
    let pipeline = PipelineDescriptor::builder()
        .stage(stages::ACCOUNT_IMPORT_PROBE_PASSIVE, "被动探活（零会话）")
        .stage(
            stages::ACCOUNT_IMPORT_PROBE_HANDSHAKE,
            "零会话握手回填身份与协议能力",
        )
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some("account_import_probe".to_string()),
    )
    .with_title("导入账号轻量探活")
    .with_pipeline(pipeline);

    let spawned = service.spawn_pipeline_task(spec, move |cx: TaskContext| async move {
        let total = instances.len() as u64;
        {
            let mut stage = cx.enter_stage(stages::ACCOUNT_IMPORT_PROBE_PASSIVE);
            for (index, instance_id) in instances.iter().enumerate() {
                if cx.is_cancelled() {
                    return Err(InfraError::Cancelled("导入探活已取消".to_string()));
                }
                stage.progress(index as u64, Some(total), Some(instance_id.to_string()));
                if let Err(error) = provider.probe_passive(instance_id).await {
                    stage.record_failure(
                        "account_import_probe_passive",
                        error.user_message(),
                        true,
                    );
                }
            }
            stage.progress(total, Some(total), Some("被动探活完成".to_string()));
        }
        {
            let mut stage = cx.enter_stage(stages::ACCOUNT_IMPORT_PROBE_HANDSHAKE);
            for (index, instance_id) in instances.iter().enumerate() {
                if cx.is_cancelled() {
                    return Err(InfraError::Cancelled("导入探活已取消".to_string()));
                }
                stage.progress(index as u64, Some(total), Some(instance_id.to_string()));
                if let Err(error) = provider.handshake_capabilities(instance_id).await {
                    stage.record_failure(
                        "account_import_probe_handshake",
                        error.user_message(),
                        true,
                    );
                }
            }
            stage.progress(total, Some(total), Some("握手完成".to_string()));
        }
        Ok(TaskOutput::with_summary(
            serde_json::json!({ "probed": instances.len() }),
            "导入账号轻量探活完成",
        ))
    });
    if let Err(error) = spawned {
        tracing::warn!(%error, "failed to dispatch the imported-account probe pipeline task");
    }
}

/// Applies the import and returns what it did.
///
/// `auto_probe` gates the probe pipeline: a bulk import that immediately spawns a vendor
/// subprocess per account is slow and an easy way to trip upstream rate limiting, so the
/// host dispatches it only when the user explicitly asked for it.
#[tauri::command]
pub(crate) async fn apply_account_import(
    state: State<'_, AppState>,
    params: AccountImportParams,
) -> RuntimeAppResult<AccountImportReportView> {
    let adapter_id = require_adapter_id(&params.adapter_id)?;
    let path = explicit_path(params.path.as_deref());
    let selected = params
        .selected_instance_ids
        .as_ref()
        .map(|ids| {
            ids.iter()
                .map(|id| parse_instance_id(id))
                .collect::<RuntimeAppResult<Vec<ProviderInstanceId>>>()
        })
        .transpose()?;
    let report: AccountImportReport = state
        .provider_service
        .apply_account_import_with_progress(
            adapter_id,
            path.as_deref(),
            selected.as_deref(),
            params.auto_probe,
            None,
        )
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    if params.auto_probe {
        dispatch_import_probe_task(&state, report.probed.clone());
    }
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
