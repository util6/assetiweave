use std::sync::Arc;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, ConflictPolicy, InfraError, InfraResult, PipelineDescriptor,
    TaskHandle, TaskKind, TaskOutput, TaskSpec,
};
use agent_providers::{
    acp_market::effective_runtime_driver,
    runtime::{ProgressCallback, ProviderProgress},
    runtime_driver_for_agent, AcpMarketEntry, DriverKind, ManagedRuntimeRequest, PackageRunnerKind,
    ProviderInstanceConfig, ProviderInstanceId, ProviderRuntimeRecord, ProviderService,
    ProviderServiceError, RuntimeForm,
};

use super::check::task_view_from_handle;
use super::market::market_source;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AcpRuntimeActionParams {
    pub(crate) agent_id: String,
    #[serde(default)]
    pub(crate) distribution: Option<String>,
}

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UninstallProviderRuntimeParams {
    pub(crate) driver: String,
    #[serde(default)]
    pub(crate) disable_instances: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DistributionPreference {
    Auto,
    BinaryArchive,
    Npx,
    Uvx,
}

impl DistributionPreference {
    fn parse(raw: Option<&str>) -> RuntimeAppResult<Self> {
        let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(Self::Auto);
        };
        match value {
            "auto" => Ok(Self::Auto),
            "binary" | "binary_archive" => Ok(Self::BinaryArchive),
            "npx" => Ok(Self::Npx),
            "uvx" => Ok(Self::Uvx),
            other => Err(AppError::Validation(format!(
                "不支持的分发形态「{other}」（支持 auto / binary_archive / npx / uvx）"
            ))),
        }
    }

    fn resolve(
        self,
        entry: &AcpMarketEntry,
        installed: Option<RuntimeForm>,
    ) -> Result<RuntimeForm, String> {
        let explicit = match self {
            Self::Auto => None,
            Self::BinaryArchive => Some(RuntimeForm::BinaryArchive),
            Self::Npx => Some(RuntimeForm::Npx),
            Self::Uvx => Some(RuntimeForm::Uvx),
        };
        if let Some(form) = explicit {
            if is_form_available(entry, form) {
                return Ok(form);
            }
            return Err(format!(
                "「{}」在当前平台没有可用的 {} 分发包。",
                entry.name,
                form.as_str()
            ));
        }
        if let Some(form) =
            installed.filter(|form| form.is_managed() && is_form_available(entry, *form))
        {
            return Ok(form);
        }
        if is_form_available(entry, RuntimeForm::BinaryArchive) {
            return Ok(RuntimeForm::BinaryArchive);
        }
        if is_form_available(entry, RuntimeForm::Npx) {
            return Ok(RuntimeForm::Npx);
        }
        if is_form_available(entry, RuntimeForm::Uvx) {
            return Ok(RuntimeForm::Uvx);
        }
        Err(format!(
            "「{}」当前没有适配本机平台的可安装分发包。",
            entry.name
        ))
    }
}

fn is_form_available(entry: &AcpMarketEntry, form: RuntimeForm) -> bool {
    match form {
        RuntimeForm::BinaryArchive => entry.usable_binary().is_some(),
        RuntimeForm::Npx => entry.package_form(RuntimeForm::Npx).is_some(),
        RuntimeForm::Uvx => entry.package_form(RuntimeForm::Uvx).is_some(),
        RuntimeForm::CustomCommand => false,
    }
}

fn request_for_form(
    entry: &AcpMarketEntry,
    form: RuntimeForm,
) -> Result<ManagedRuntimeRequest, String> {
    match form {
        RuntimeForm::BinaryArchive => entry
            .binary_install()
            .map(ManagedRuntimeRequest::Binary)
            .ok_or_else(|| format!("「{}」缺少当前平台的二进制构建信息。", entry.name)),
        RuntimeForm::Npx => entry
            .package_install(PackageRunnerKind::Npx)
            .map(ManagedRuntimeRequest::Package)
            .ok_or_else(|| format!("「{}」未提供 npx 分发包。", entry.name)),
        RuntimeForm::Uvx => entry
            .package_install(PackageRunnerKind::Uvx)
            .map(ManagedRuntimeRequest::Package)
            .ok_or_else(|| format!("「{}」未提供 uvx 分发包。", entry.name)),
        RuntimeForm::CustomCommand => Err("自定义命令不能通过 ACP 市场安装或升级。".to_string()),
    }
}

/// Maps `ProviderServiceError` into a stable diagnostic `(code, bilingual_message, retryable)`
/// so both Task Center failures and inline UI banners present actionable guidance.
pub(super) fn format_provider_error(error: &ProviderServiceError) -> (String, String, bool) {
    match error {
        ProviderServiceError::RuntimeHasActiveSessions {
            driver,
            active_sessions,
        } => (
            "runtime_active_sessions".to_string(),
            format!(
                "活跃会话租约占用，已安全拦截卸载（{driver} 当前仍有 {active_sessions} 个活跃会话正在运行）。请等待或关闭相关会话后再重试。[active_sessions={active_sessions}]"
            ),
            true,
        ),
        ProviderServiceError::RuntimeInUse {
            driver,
            instance_count,
        } => (
            "runtime_in_use".to_string(),
            format!(
                "运行时仍被 {instance_count} 个已启用实例使用（{driver}），请先停用相关实例后再卸载。[enabled_instances={instance_count}]"
            ),
            true,
        ),
        ProviderServiceError::RuntimeHostMissing { runner, hint } => (
            "runtime_host_missing".to_string(),
            format!(
                "宿主缺少 `{runner}` 运行器，无法准备受管包环境：{hint}。请在系统安装 `{runner}` 后重试，或切换为「二进制包」分发形态。[missing_runner={runner}]"
            ),
            false,
        ),
        ProviderServiceError::RuntimeManualOnly { driver } => (
            "runtime_manual_only".to_string(),
            format!(
                "运行时「{driver}」为手动或系统环境维护，应用不会修改或卸载外部可执行文件。[manual_only]"
            ),
            false,
        ),
        ProviderServiceError::MaintenanceBusy { target } => (
            "maintenance_busy".to_string(),
            format!(
                "目标「{target}」正在执行其他维护操作（单飞锁冲突），请等待当前任务完成后再试。[maintenance_busy]"
            ),
            true,
        ),
        ProviderServiceError::Registry(err) => (
            "plugin_registry_error".to_string(),
            format!("ACP 注册表访问失败，请检查网络连接或使用离线缓存：{err}"),
            true,
        ),
        ProviderServiceError::PackageRunner(err) => (
            "package_runner_error".to_string(),
            format!("受管包运行器准备失败：{err}"),
            false,
        ),
        _ => (error.code().to_string(), error.user_message(), false),
    }
}

async fn ensure_default_acp_instance(
    provider: &ProviderService,
    entry: &AcpMarketEntry,
    driver: &DriverKind,
) -> Result<Option<ProviderInstanceId>, ProviderServiceError> {
    let existing = provider.list_instances().await?;
    if let Some(found) = existing
        .iter()
        .find(|record| effective_runtime_driver(&record.config) == *driver)
    {
        if !found.config.enabled {
            provider
                .set_instance_enabled(found.instance_id(), true)
                .await?;
        }
        return Ok(Some(found.config.instance_id.clone()));
    }
    let Ok(instance_id) = ProviderInstanceId::parse(entry.id.as_str()) else {
        return Ok(None);
    };
    if let Ok(found) = provider.get_instance(&instance_id).await {
        return Ok(Some(found.config.instance_id));
    }
    let mut config = ProviderInstanceConfig::new(instance_id.clone(), DriverKind::GenericAcp);
    config.display_name = Some(if entry.name.trim().is_empty() {
        entry.id.clone()
    } else {
        entry.name.clone()
    });
    config.driver_config = Some(serde_json::json!({ "agent": entry.id }));
    provider.create_instance(config, None).await?;
    Ok(Some(instance_id))
}

fn progress_bridge(cx: &TaskContext) -> ProgressCallback {
    let progress_handle = cx.progress();
    Arc::new(move |frame: ProviderProgress| {
        progress_handle.progress(frame.completed, frame.total, frame.message.as_deref());
    })
}

async fn run_install_or_upgrade_pipeline(
    provider: Arc<ProviderService>,
    source: String,
    agent_id: String,
    preference: DistributionPreference,
    is_upgrade: bool,
    cx: TaskContext,
) -> InfraResult<serde_json::Value> {
    let driver = runtime_driver_for_agent(&agent_id);
    let action_name = if is_upgrade { "upgrade" } else { "install" };

    // Stage 1: fetch catalog & validate target + distribution form
    let (entry, request, form) = {
        let mut guard = cx.enter_stage(stages::PROVIDER_RUNTIME_FETCH);
        guard.set_metadata(Some(serde_json::json!({
            "action": action_name,
            "agentId": agent_id,
            "driver": driver.as_str(),
        })));
        guard.progress(0, Some(1), Some("正在拉取目录与校验分发形态".to_string()));

        let existing = match provider.runtime_for(&driver).await {
            Ok(existing) => existing,
            Err(error) => {
                let (code, message, retryable) = format_provider_error(&error);
                guard.record_failure(&code, message.clone(), retryable);
                return Err(InfraError::external(message));
            }
        };
        if is_upgrade {
            match existing.as_ref() {
                None => {
                    let message = format!("未找到已安装的受管运行时「{agent_id}」，请先执行安装。");
                    guard.record_failure("not_found", message.clone(), false);
                    return Err(InfraError::NotFound(message));
                }
                Some(record)
                    if !record.form.is_some_and(|f| f.is_managed())
                        || record.source != agent_providers::RuntimeSource::Managed =>
                {
                    let err = ProviderServiceError::RuntimeManualOnly {
                        driver: driver.to_string(),
                    };
                    let (code, message, retryable) = format_provider_error(&err);
                    guard.record_failure(&code, message.clone(), retryable);
                    return Err(InfraError::external(message));
                }
                _ => {}
            }
        }

        let catalog = match provider.acp_market_catalog(&source).await {
            Ok(catalog) => catalog,
            Err(error) => {
                let (code, message, retryable) = format_provider_error(&error);
                guard.record_failure(&code, message.clone(), retryable);
                return Err(InfraError::external(message));
            }
        };
        let Some(entry) = catalog.entries.into_iter().find(|e| e.id == agent_id) else {
            let message = format!("ACP 市场中未找到代理「{agent_id}」");
            guard.record_failure("not_found", message.clone(), false);
            return Err(InfraError::NotFound(message));
        };
        let installed_form = existing.and_then(|record| record.form);
        let form = match preference.resolve(&entry, installed_form) {
            Ok(form) => form,
            Err(message) => {
                guard.record_failure("distribution_unavailable", message.clone(), false);
                return Err(InfraError::Validation(message));
            }
        };
        let request = match request_for_form(&entry, form) {
            Ok(request) => request,
            Err(message) => {
                guard.record_failure("distribution_unavailable", message.clone(), false);
                return Err(InfraError::Validation(message));
            }
        };
        guard.progress(
            1,
            Some(1),
            Some(format!("已选定分发形态：{}", form.as_str())),
        );
        (entry, request, form)
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("运行时安装任务已取消".to_string()));
    }

    // Stage 2: download / prepare runner / promote / activate instance
    let (record, instance_ids): (ProviderRuntimeRecord, Vec<ProviderInstanceId>) = {
        let mut guard = cx.enter_stage(stages::PROVIDER_RUNTIME_INSTALL);
        guard.progress(
            0,
            Some(1),
            Some(if is_upgrade {
                "正在升级受管运行时".to_string()
            } else {
                "正在安装受管运行时".to_string()
            }),
        );
        let callback = progress_bridge(&cx);
        let installed = if is_upgrade {
            provider
                .upgrade_managed_runtime(&driver, request, Some(callback))
                .await
        } else {
            match request {
                ManagedRuntimeRequest::Binary(spec) => {
                    provider
                        .install_binary_runtime(&driver, spec, Some(callback))
                        .await
                }
                ManagedRuntimeRequest::Package(spec) => {
                    provider
                        .install_package_runtime(&driver, spec, Some(callback))
                        .await
                }
            }
        };
        let record = match installed {
            Ok(record) => record,
            Err(error) => {
                let (code, message, retryable) = format_provider_error(&error);
                guard.record_failure(&code, message.clone(), retryable);
                return Err(InfraError::external(message));
            }
        };

        let mut instance_ids = Vec::new();
        if !is_upgrade {
            match ensure_default_acp_instance(&provider, &entry, &driver).await {
                Ok(Some(id)) => instance_ids.push(id),
                Ok(None) => {}
                Err(error) => {
                    let (code, message, retryable) = format_provider_error(&error);
                    guard.record_failure(&code, message.clone(), retryable);
                    return Err(InfraError::external(message));
                }
            }
        } else if let Ok(instances) = provider.list_instances().await {
            for inst in instances {
                if effective_runtime_driver(&inst.config) == driver {
                    instance_ids.push(inst.config.instance_id);
                }
            }
        }
        guard.progress(1, Some(1), Some("台账与实例激活完成".to_string()));
        (record, instance_ids)
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("运行时验证阶段已取消".to_string()));
    }

    // Stage 3: passive health verification (updates cached status snapshot without spawning subprocesses)
    let mut guard = cx.enter_stage(stages::PROVIDER_RUNTIME_VERIFY);
    guard.progress(0, Some(1), Some("正在进行被动健康复核".to_string()));
    for instance_id in &instance_ids {
        if let Err(error) = provider.probe_passive(instance_id).await {
            let (code, message, retryable) = format_provider_error(&error);
            guard.record_failure(&code, message.clone(), retryable);
            return Err(InfraError::external(message));
        }
    }
    guard.progress(1, Some(1), Some("健康复核完成".to_string()));

    Ok(serde_json::json!({
        "action": action_name,
        "agentId": agent_id,
        "driver": driver.as_str(),
        "version": record.version,
        "form": form.as_str(),
    }))
}

async fn run_uninstall_pipeline(
    provider: Arc<ProviderService>,
    driver: DriverKind,
    disable_instances: bool,
    cx: TaskContext,
) -> InfraResult<serde_json::Value> {
    let affected_instances: Vec<ProviderInstanceId> = {
        let mut guard = cx.enter_stage(stages::PROVIDER_RUNTIME_PREFLIGHT);
        guard.set_metadata(Some(serde_json::json!({
            "action": "uninstall",
            "driver": driver.as_str(),
        })));
        guard.progress(0, Some(1), Some("正在检查会话租约与实例占用".to_string()));

        // Check active session leases BEFORE disabling any instances, so a live
        // session never gets its instance disabled by a blocked uninstall.
        let active_sessions = provider.active_session_count(&driver);
        if active_sessions > 0 {
            let err = ProviderServiceError::RuntimeHasActiveSessions {
                driver: driver.to_string(),
                active_sessions,
            };
            let (code, message, retryable) = format_provider_error(&err);
            guard.record_failure(&code, message.clone(), retryable);
            return Err(InfraError::external(message));
        }

        let instances = match provider.list_instances().await {
            Ok(list) => list,
            Err(error) => {
                let (code, message, retryable) = format_provider_error(&error);
                guard.record_failure(&code, message.clone(), retryable);
                return Err(InfraError::external(message));
            }
        };
        let matching: Vec<_> = instances
            .into_iter()
            .filter(|inst| effective_runtime_driver(&inst.config) == driver)
            .collect();

        let mut affected = Vec::with_capacity(matching.len());
        for inst in &matching {
            affected.push(inst.config.instance_id.clone());
            if disable_instances && inst.config.enabled {
                if let Err(error) = provider
                    .set_instance_enabled(inst.instance_id(), false)
                    .await
                {
                    let (code, message, retryable) = format_provider_error(&error);
                    guard.record_failure(&code, message.clone(), retryable);
                    return Err(InfraError::external(message));
                }
            }
        }
        guard.progress(1, Some(1), Some("前置检查完成".to_string()));
        affected
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("安全卸载已取消".to_string()));
    }

    let mut guard = cx.enter_stage(stages::PROVIDER_RUNTIME_REMOVE);
    guard.progress(0, Some(1), Some("正在安全移除受管版本目录".to_string()));
    if let Err(error) = provider.uninstall_runtime(&driver).await {
        let (code, message, retryable) = format_provider_error(&error);
        guard.record_failure(&code, message.clone(), retryable);
        return Err(InfraError::external(message));
    }
    for instance_id in &affected_instances {
        let _ = provider.probe_passive(instance_id).await;
    }
    guard.progress(1, Some(1), Some("受管运行时已安全卸载".to_string()));

    Ok(serde_json::json!({
        "action": "uninstall",
        "driver": driver.as_str(),
        "disabledInstances": if disable_instances { affected_instances.len() } else { 0 },
    }))
}

pub(super) fn spawn_install_or_upgrade_task(
    runtime: &Arc<crate::backend::infrastructure::runtime::AppRuntime>,
    provider: Arc<ProviderService>,
    source: String,
    agent_id: String,
    preference: DistributionPreference,
    is_upgrade: bool,
) -> RuntimeAppResult<TaskHandle<serde_json::Value>> {
    let driver = runtime_driver_for_agent(&agent_id);
    let service = AppService::from_runtime(runtime);
    let title = if is_upgrade {
        format!("升级 ACP 运行时 · {agent_id}")
    } else {
        format!("安装 ACP 运行时 · {agent_id}")
    };
    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_RUNTIME_FETCH, "拉取校验制品")
        .stage(stages::PROVIDER_RUNTIME_INSTALL, "落盘激活运行时")
        .stage(stages::PROVIDER_RUNTIME_VERIFY, "被动健康复核")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("provider_runtime_maint:{}", driver.as_str())),
    )
    .with_title(title)
    .with_conflict_key(format!("provider_runtime:{}", driver.as_str()))
    .with_conflict_policy(ConflictPolicy::Reject)
    .with_pipeline(pipeline);

    service.spawn_pipeline_task(spec, move |cx| async move {
        let summary =
            run_install_or_upgrade_pipeline(provider, source, agent_id, preference, is_upgrade, cx)
                .await?;
        let text = if is_upgrade {
            "ACP 运行时升级完成"
        } else {
            "ACP 运行时安装完成"
        };
        Ok(TaskOutput::with_summary(summary, text))
    })
}

pub(super) fn spawn_uninstall_task(
    runtime: &Arc<crate::backend::infrastructure::runtime::AppRuntime>,
    provider: Arc<ProviderService>,
    driver: DriverKind,
    disable_instances: bool,
) -> RuntimeAppResult<TaskHandle<serde_json::Value>> {
    let service = AppService::from_runtime(runtime);
    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_RUNTIME_PREFLIGHT, "检查会话与实例占用")
        .stage(stages::PROVIDER_RUNTIME_REMOVE, "移除受管版本目录")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("provider_runtime_maint:{}", driver.as_str())),
    )
    .with_title(format!("安全卸载运行时 · {}", driver.as_str()))
    .with_conflict_key(format!("provider_runtime:{}", driver.as_str()))
    .with_conflict_policy(ConflictPolicy::Reject)
    .with_pipeline(pipeline);

    service.spawn_pipeline_task(spec, move |cx| async move {
        let summary = run_uninstall_pipeline(provider, driver, disable_instances, cx).await?;
        Ok(TaskOutput::with_summary(summary, "受管运行时已安全卸载"))
    })
}

/// Installs an ACP marketplace runtime (`binary_archive` / `npx` / `uvx`) via
/// an ADR-0017 three-stage pipeline.
#[tauri::command]
pub(crate) fn install_acp_market_runtime(
    state: State<'_, AppState>,
    params: AcpRuntimeActionParams,
) -> RuntimeAppResult<TaskView> {
    let agent_id = params.agent_id.trim().to_string();
    if agent_id.is_empty() {
        return Err(AppError::Validation("ACP 代理 ID 不能为空".to_string()));
    }
    let preference = DistributionPreference::parse(params.distribution.as_deref())?;
    let handle = spawn_install_or_upgrade_task(
        &state.runtime,
        state.provider_service.clone(),
        market_source(),
        agent_id,
        preference,
        false,
    )?;
    task_view_from_handle(&state, handle)
}

/// Upgrades an existing app-managed ACP runtime in place via an ADR-0017
/// three-stage pipeline.
#[tauri::command]
pub(crate) fn upgrade_acp_market_runtime(
    state: State<'_, AppState>,
    params: AcpRuntimeActionParams,
) -> RuntimeAppResult<TaskView> {
    let agent_id = params.agent_id.trim().to_string();
    if agent_id.is_empty() {
        return Err(AppError::Validation("ACP 代理 ID 不能为空".to_string()));
    }
    let preference = DistributionPreference::parse(params.distribution.as_deref())?;
    let handle = spawn_install_or_upgrade_task(
        &state.runtime,
        state.provider_service.clone(),
        market_source(),
        agent_id,
        preference,
        true,
    )?;
    task_view_from_handle(&state, handle)
}

/// Safely uninstalls an app-managed runtime via an ADR-0017 two-stage pipeline,
/// refusing removal whenever active session leases or enabled instances exist.
#[tauri::command]
pub(crate) fn uninstall_provider_runtime(
    state: State<'_, AppState>,
    params: UninstallProviderRuntimeParams,
) -> RuntimeAppResult<TaskView> {
    let driver = DriverKind::parse(params.driver.trim())
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let disable_instances = params.disable_instances.unwrap_or(false);
    let handle = spawn_uninstall_task(
        &state.runtime,
        state.provider_service.clone(),
        driver,
        disable_instances,
    )?;
    task_view_from_handle(&state, handle)
}
