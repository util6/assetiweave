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
    acp_market::effective_runtime_driver, runtime_driver_for_agent, AcpDistributionAvailability,
    AcpMarketCatalog, AcpMarketEntry, DriverKind, ProviderRuntimeRecord, ProviderService,
    ProviderServiceError, RuntimeForm, UpdateStatus, ACP_REGISTRY_SOURCE,
};

use super::check::task_view_from_handle;

/// Overrides the official ACP registry endpoint (mirrors, air-gapped builds,
/// and local mock integration tests).
pub(crate) const ACP_MARKET_SOURCE_ENV: &str = "ASSETIWEAVE_ACP_MARKET_SOURCE";

pub(super) fn market_source() -> String {
    std::env::var(ACP_MARKET_SOURCE_ENV)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ACP_REGISTRY_SOURCE.to_string())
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
    pub(crate) distributions: Vec<AcpDistributionView>,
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
                let driver = runtime_driver_for_agent(&entry.id);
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
            distributions: entry
                .distributions
                .iter()
                .map(AcpDistributionView::from_availability)
                .collect(),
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
    let service = state.provider_service.clone();
    let catalog = service
        .acp_market_catalog_passive()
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
    Ok(AcpMarketCatalogView::from_parts(
        catalog,
        runtimes,
        &enabled_by_driver,
    ))
}

#[derive(Debug, Default, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CheckAcpMarketUpdatesParams {
    #[serde(default)]
    pub(crate) agent_id: Option<String>,
}

pub(super) async fn run_market_refresh_pipeline(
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
        match provider.acp_market_catalog(&source).await {
            Ok(catalog) => {
                guard.record_metric("market_entries", catalog.entries.len() as u64);
                guard.progress(1, Some(1), Some("注册表快照就绪".to_string()));
                catalog
            }
            Err(error) => {
                let (code, message, retryable) = format_market_error(&error);
                guard.record_failure(&code, message.clone(), retryable);
                return Err(InfraError::external(message));
            }
        }
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("ACP 市场检查已取消".to_string()));
    }

    let mut guard = cx.enter_stage(stages::PROVIDER_MARKET_SYNTHESIZE);
    guard.progress(0, Some(1), Some("正在比对平台与四态更新".to_string()));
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

pub(super) fn format_market_error(error: &ProviderServiceError) -> (String, String, bool) {
    match error {
        ProviderServiceError::Registry(err) => (
            "plugin_registry_error".to_string(),
            format!("ACP 注册表访问失败，请检查网络连接或使用离线缓存：{err}"),
            true,
        ),
        _ => (error.code().to_string(), error.user_message(), false),
    }
}

pub(super) fn spawn_market_refresh_task(
    runtime: &Arc<crate::backend::infrastructure::runtime::AppRuntime>,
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

    service.spawn_pipeline_task(spec, move |cx| async move {
        let summary = run_market_refresh_pipeline(provider, source, agent_id, action, cx).await?;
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
pub(crate) fn refresh_acp_market_catalog(state: State<'_, AppState>) -> RuntimeAppResult<TaskView> {
    let handle = spawn_market_refresh_task(
        &state.runtime,
        state.provider_service.clone(),
        market_source(),
        None,
    )?;
    task_view_from_handle(&state, handle)
}

/// Checks four-state updates for one ACP agent or all installed ACP agents via
/// an ADR-0017 two-stage pipeline.
#[tauri::command]
pub(crate) fn check_acp_market_updates(
    state: State<'_, AppState>,
    params: Option<CheckAcpMarketUpdatesParams>,
) -> RuntimeAppResult<TaskView> {
    let agent_id = params
        .and_then(|p| p.agent_id)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let handle = spawn_market_refresh_task(
        &state.runtime,
        state.provider_service.clone(),
        market_source(),
        agent_id,
    )?;
    task_view_from_handle(&state, handle)
}
