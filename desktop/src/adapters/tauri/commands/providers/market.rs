use asset_service::brand_icons::AcpMarketIconCandidate;
use asset_service::AppService;
use std::collections::HashMap;
use std::sync::Arc;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, ConflictPolicy, InfraError, InfraResult, PipelineDescriptor,
    TaskKind, TaskOutput, TaskSpec,
};
use agent_providers::{
    acp_market::{effective_runtime_driver, url_origin_prefix},
    runtime_driver_for_agent, AcpDistributionAvailability, AcpMarketCatalog, AcpMarketEntry,
    AcpRegistrySource, DriverKind, ProviderRuntimeRecord, ProviderService, RuntimeForm,
    UpdateStatus, ACP_REGISTRY_SOURCE,
};

use super::check::task_view_from_handle;
use super::lifecycle_support::fail_stage_with_provider_error;

/// Resolves the ACP registry source through [`ProviderService`].
///
/// Precedence and storage remain owned by `agent_providers` (ADR-0016).
pub(super) async fn resolve_market_source(state: &AppState) -> RuntimeAppResult<AcpRegistrySource> {
    state
        .provider_service
        .acp_market_registry_source()
        .await
        .map_err(|error| AppError::External(error.user_message()))
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpRegistrySourceView {
    /// Effective source (https URL or absolute local path).
    pub(crate) source: String,
    /// `explicit` | `env` | `database` | `default`.
    pub(crate) origin: String,
    /// The official CDN default, so the UI can offer "restore default".
    pub(crate) default_source: String,
}

impl AcpRegistrySourceView {
    fn from_resolution(resolved: AcpRegistrySource) -> Self {
        Self {
            source: resolved.source,
            origin: resolved.origin.as_str().to_string(),
            default_source: ACP_REGISTRY_SOURCE.to_string(),
        }
    }
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetAcpRegistrySourceParams {
    pub(crate) source: String,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpDistributionView {
    pub(crate) kind: String,
    pub(crate) platform: Option<String>,
    pub(crate) platform_matched: bool,
    pub(crate) available_platforms: Vec<String>,
    pub(crate) package: Option<String>,
    pub(crate) command: Option<String>,
    pub(crate) has_sha256: bool,
    pub(crate) size: Option<u64>,
    pub(crate) args: Vec<String>,
}

impl AcpDistributionView {
    fn from_availability(item: &AcpDistributionAvailability) -> Self {
        Self {
            kind: item.kind.as_str().to_string(),
            platform: item.platform.clone(),
            platform_matched: item.platform_matched,
            available_platforms: item.available_platforms.clone(),
            package: item.package.clone(),
            command: item.command.clone(),
            has_sha256: item.sha256.is_some(),
            size: item.size,
            args: item.args.clone(),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpMarketEntryView {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) version: String,
    pub(crate) description: String,
    pub(crate) repository_url: Option<String>,
    pub(crate) website_url: Option<String>,
    pub(crate) authors: Vec<String>,
    pub(crate) license: Option<String>,
    pub(crate) license_url: Option<String>,
    /// Already filtered to the official CDN host by `agent_providers`.
    pub(crate) icon_url: Option<String>,
    pub(crate) distributions: Vec<AcpDistributionView>,
    /// `first_class` | `registry`.
    pub(crate) catalog_tier: String,
    /// Whether the app can install / upgrade / uninstall this entry itself.
    pub(crate) managed_install_supported: bool,
    /// Built-in driver slug owning a first-class engine (`None` for registry cards).
    pub(crate) builtin_driver: Option<String>,
    /// Official installation guide for engines the app never installs itself.
    pub(crate) install_guide_url: Option<String>,
    pub(crate) installed: bool,
    pub(crate) managed: bool,
    pub(crate) local_version: Option<String>,
    pub(crate) installed_form: Option<String>,
    pub(crate) enabled_instances: u64,
    pub(crate) update: Option<UpdateStatus>,
}

#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpMarketCatalogView {
    pub(crate) source: String,
    pub(crate) offline: bool,
    pub(crate) fetched_at: String,
    pub(crate) cached_at: Option<String>,
    pub(crate) notice: Option<String>,
    pub(crate) entries: Vec<AcpMarketEntryView>,
}

impl AcpMarketCatalogView {
    fn from_parts(
        catalog: AcpMarketCatalog,
        runtimes: Vec<ProviderRuntimeRecord>,
        enabled_by_driver: &HashMap<DriverKind, u64>,
    ) -> Self {
        let forms_by_driver: HashMap<DriverKind, Option<RuntimeForm>> = runtimes
            .into_iter()
            .map(|record| (record.driver, record.form))
            .collect();
        let is_offline = catalog.is_offline();
        let entries = catalog
            .entries
            .into_iter()
            .map(|entry| {
                // A first-class entry carries its built-in driver; a registry
                // card falls back to the per-agent custom ledger family.
                let driver = entry
                    .builtin_driver
                    .clone()
                    .unwrap_or_else(|| runtime_driver_for_agent(&entry.id));
                let installed_form = forms_by_driver
                    .get(&driver)
                    .and_then(|form| *form)
                    .map(|form| form.as_str().to_string());
                let enabled_instances = enabled_by_driver.get(&driver).copied().unwrap_or(0);
                AcpMarketEntryView::from_entry(entry, installed_form, enabled_instances)
            })
            .collect();
        Self {
            source: catalog.source.as_str().to_string(),
            offline: is_offline,
            fetched_at: catalog.fetched_at.to_rfc3339(),
            cached_at: catalog.cached_at.map(|ts| ts.to_rfc3339()),
            notice: catalog.notice,
            entries,
        }
    }
}

impl AcpMarketEntryView {
    fn from_entry(
        entry: AcpMarketEntry,
        installed_form: Option<String>,
        enabled_instances: u64,
    ) -> Self {
        Self {
            id: entry.id,
            name: entry.name,
            version: entry.version,
            description: entry.description,
            repository_url: entry.repository_url,
            website_url: entry.website_url,
            authors: entry.authors,
            license: entry.license,
            license_url: entry.license_url,
            icon_url: entry.icon_url,
            distributions: entry
                .distributions
                .iter()
                .map(AcpDistributionView::from_availability)
                .collect(),
            catalog_tier: entry.catalog_tier.as_str().to_string(),
            managed_install_supported: entry.managed_install_supported,
            builtin_driver: entry
                .builtin_driver
                .as_ref()
                .map(|driver| driver.as_str().to_string()),
            install_guide_url: entry.install_guide_url,
            installed: entry.installed,
            managed: entry.managed,
            local_version: entry.local_version,
            installed_form,
            enabled_instances,
            update: entry.update,
        }
    }
}

/// Passive read of the ACP marketplace catalog: reads disk cache or curated
/// builtin snapshot without making any network request or spawning subprocesses.
#[tauri::command]
pub(crate) async fn get_acp_market_catalog(
    state: State<'_, AppState>,
) -> RuntimeAppResult<AcpMarketCatalogView> {
    let source = resolve_market_source(&state).await?;
    let service = state.provider_service.clone();
    let catalog = service
        .acp_market_catalog_passive(&source.source)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let runtimes = service
        .list_runtimes()
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let instances = service
        .list_instances()
        .await
        .map_err(|error| AppError::External(error.user_message()))?;
    let mut enabled_by_driver: HashMap<DriverKind, u64> = HashMap::new();
    for instance in instances {
        if instance.config.enabled {
            let driver = effective_runtime_driver(&instance.config);
            *enabled_by_driver.entry(driver).or_insert(0) += 1;
        }
    }
    let icon_candidates = project_acp_icon_candidates(&catalog.entries);
    let allowed_prefixes = allowed_icon_prefixes_for_source(&source.source);
    if let Err(error) = AppService::from_runtime(&state.runtime)
        .spawn_acp_market_icon_cache_if_needed(icon_candidates, allowed_prefixes)
        .await
    {
        tracing::debug!(
            action = "brand_icon.acp_cache.passive_schedule_error",
            %error,
            "failed to schedule passive ACP market icon caching"
        );
    }

    Ok(AcpMarketCatalogView::from_parts(
        catalog,
        runtimes,
        &enabled_by_driver,
    ))
}

fn project_acp_icon_candidates(entries: &[AcpMarketEntry]) -> Vec<AcpMarketIconCandidate> {
    entries
        .iter()
        .map(|entry| AcpMarketIconCandidate {
            id: entry.id.clone(),
            display_name: entry.name.clone(),
            icon_url: entry.icon_url.clone(),
        })
        .collect()
}

fn allowed_icon_prefixes_for_source(source: &str) -> Vec<String> {
    url_origin_prefix(source.trim()).into_iter().collect()
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckAcpMarketUpdatesParams {
    #[serde(default)]
    pub(crate) agent_id: Option<String>,
}

pub(super) async fn run_market_refresh_pipeline(
    app_service: AppService,
    provider: Arc<ProviderService>,
    source: String,
    agent_id: Option<String>,
    action: &'static str,
    cx: TaskContext,
) -> InfraResult<serde_json::Value> {
    let catalog = {
        let mut guard = cx.enter_stage(stages::PROVIDER_MARKET_FETCH);
        guard.set_metadata(Some(serde_json::json!({
            "action": action,
            "agentId": agent_id,
        })));
        guard.progress(0, Some(1), Some("正在拉取官方 ACP 注册表".to_string()));
        let catalog = provider
            .acp_market_catalog(&source)
            .await
            .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
        guard.record_metric("market_entries", catalog.entries.len() as u64);
        guard.progress(1, Some(1), Some("注册表快照就绪".to_string()));
        catalog
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("ACP 市场检查已取消".to_string()));
    }

    let mut guard = cx.enter_stage(stages::PROVIDER_MARKET_SYNTHESIZE);
    guard.progress(0, Some(1), Some("正在比对平台与四态更新".to_string()));
    let icon_candidates = project_acp_icon_candidates(&catalog.entries);
    let allowed_prefixes = allowed_icon_prefixes_for_source(&source);
    match app_service
        .cache_acp_market_icons(&icon_candidates, &allowed_prefixes)
        .await
    {
        Ok(cached_count) => {
            guard.record_metric("cached_market_icons", cached_count as u64);
        }
        Err(error) => {
            tracing::warn!(
                action = "brand_icon.acp_cache.refresh_error",
                %error,
                "failed to cache ACP market SVG icons during refresh"
            );
        }
    }
    if let Some(target_id) = agent_id.as_deref() {
        let Some(entry) = catalog.entries.iter().find(|entry| entry.id == target_id) else {
            let message = format!("ACP 市场中未找到代理「{target_id}」");
            guard.record_failure("not_found", message.clone(), false);
            return Err(InfraError::NotFound(message));
        };
        let update_state = entry
            .update
            .as_ref()
            .map(|status| status.title_key())
            .unwrap_or("not_installed");
        guard.progress(1, Some(1), Some("单项更新比对完成".to_string()));
        return Ok(serde_json::json!({
            "action": action,
            "agentId": entry.id,
            "version": entry.version,
            "localVersion": entry.local_version,
            "updateState": update_state,
            "source": catalog.source.as_str(),
            "offline": catalog.is_offline(),
        }));
    }

    let installed_count = catalog
        .entries
        .iter()
        .filter(|entry| entry.installed)
        .count();
    let update_available_count = catalog
        .entries
        .iter()
        .filter(|entry| matches!(entry.update, Some(UpdateStatus::UpdateAvailable { .. })))
        .count();
    guard.record_metric("installed_entries", installed_count as u64);
    guard.record_metric("update_available", update_available_count as u64);
    guard.progress(1, Some(1), Some("更新比对完成".to_string()));
    Ok(serde_json::json!({
        "action": action,
        "entryCount": catalog.entries.len(),
        "installedCount": installed_count,
        "updateAvailableCount": update_available_count,
        "source": catalog.source.as_str(),
        "offline": catalog.is_offline(),
        "cachedAt": catalog.cached_at.map(|ts| ts.to_rfc3339()),
    }))
}

pub(super) fn spawn_market_refresh_task(
    runtime: &Arc<asset_service::AppHost>,
    provider: Arc<ProviderService>,
    source: String,
    agent_id: Option<String>,
) -> RuntimeAppResult<crate::backend::infrastructure::tasks::TaskHandle<serde_json::Value>> {
    let service = AppService::from_runtime(runtime);
    let is_single = agent_id.is_some();
    let action = if is_single {
        "check_updates"
    } else {
        "market_refresh"
    };
    let dedup = match agent_id.as_deref() {
        Some(id) => format!("provider_market:check:{id}"),
        None => "provider_market:refresh".to_string(),
    };
    let title = if is_single {
        "检查 ACP 运行时更新"
    } else {
        "刷新 ACP 市场目录"
    };
    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_MARKET_FETCH, "拉取 ACP 注册表")
        .stage(stages::PROVIDER_MARKET_SYNTHESIZE, "合成更新清单")
        .build();
    let spec = TaskSpec::new(TaskKind::ProviderOps, Some(dedup))
        .with_title(title)
        .with_conflict_policy(ConflictPolicy::Coalesce)
        .with_pipeline(pipeline);

    let service_for_pipeline = service.clone();
    service.spawn_pipeline_task(spec, move |cx| async move {
        let summary = run_market_refresh_pipeline(
            service_for_pipeline,
            provider,
            source,
            agent_id,
            action,
            cx,
        )
        .await?;
        let text = if is_single {
            "ACP 更新检查完成"
        } else {
            "ACP 市场目录已刷新"
        };
        Ok(TaskOutput::with_summary(summary, text))
    })
}

/// Refreshes the ACP marketplace catalog via an ADR-0017 two-stage pipeline.
#[tauri::command]
pub(crate) async fn refresh_acp_market_catalog(
    state: State<'_, AppState>,
) -> RuntimeAppResult<TaskView> {
    let source = resolve_market_source(&state).await?;
    let handle = spawn_market_refresh_task(
        &state.runtime,
        state.provider_service.clone(),
        source.source,
        None,
    )?;
    task_view_from_handle(&state, handle)
}

/// Checks four-state updates for one ACP agent or all installed ACP agents via
/// an ADR-0017 two-stage pipeline.
#[tauri::command]
pub(crate) async fn check_acp_market_updates(
    state: State<'_, AppState>,
    params: Option<CheckAcpMarketUpdatesParams>,
) -> RuntimeAppResult<TaskView> {
    let agent_id = params
        .and_then(|p| p.agent_id)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let source = resolve_market_source(&state).await?;
    let handle = spawn_market_refresh_task(
        &state.runtime,
        state.provider_service.clone(),
        source.source,
        agent_id,
    )?;
    task_view_from_handle(&state, handle)
}

/// Reads the effective ACP registry source and where it came from.
#[tauri::command]
pub(crate) async fn get_acp_market_registry_source(
    state: State<'_, AppState>,
) -> RuntimeAppResult<AcpRegistrySourceView> {
    resolve_market_source(&state)
        .await
        .map(AcpRegistrySourceView::from_resolution)
}

/// Persists a validated custom ACP registry source.
///
/// Writing `control_plane.sqlite` is enough: the `providers` bell compares
/// `PRAGMA data_version` and emits `state-invalidated` within two seconds, so
/// no revision bump or manual emit happens here.
#[tauri::command]
pub(crate) async fn set_acp_market_registry_source(
    state: State<'_, AppState>,
    params: SetAcpRegistrySourceParams,
) -> RuntimeAppResult<AcpRegistrySourceView> {
    state
        .provider_service
        .set_acp_market_registry_source(&params.source)
        .await
        .map(AcpRegistrySourceView::from_resolution)
        .map_err(|error| match &error {
            agent_providers::ProviderServiceError::Invalid { .. } => {
                AppError::Validation(error.user_message())
            }
            _ => AppError::External(error.user_message()),
        })
}

/// Restores the official CDN default by dropping the persisted override.
#[tauri::command]
pub(crate) async fn reset_acp_market_registry_source(
    state: State<'_, AppState>,
) -> RuntimeAppResult<AcpRegistrySourceView> {
    state
        .provider_service
        .reset_acp_market_registry_source()
        .await
        .map(AcpRegistrySourceView::from_resolution)
        .map_err(|error| AppError::External(error.user_message()))
}
