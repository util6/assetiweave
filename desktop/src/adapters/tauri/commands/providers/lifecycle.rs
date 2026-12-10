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
    runtime_driver_for_agent, DriverKind, ManagedRuntimeRequest, ProviderInstanceId,
    ProviderRuntimeRecord, ProviderService, ProviderServiceError,
};

use super::check::task_view_from_handle;
use super::lifecycle_support::{
    ensure_default_acp_instance, fail_stage_with_provider_error, request_for_form,
    DistributionPreference,
};
use super::market::resolve_market_source;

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

        let existing = provider
            .runtime_for(&driver)
            .await
            .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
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
                    return Err(fail_stage_with_provider_error(&mut guard, &err));
                }
                _ => {}
            }
        }

        let catalog = provider
            .acp_market_catalog(&source)
            .await
            .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
        let Some(entry) = catalog.entries.into_iter().find(|e| e.id == agent_id) else {
            let message = format!("ACP 市场中未找到代理「{agent_id}」");
            guard.record_failure("not_found", message.clone(), false);
            return Err(InfraError::NotFound(message));
        };
        let installed_form = existing.and_then(|record| record.form);
        let form = preference.resolve(&entry, installed_form).map_err(|msg| {
            guard.record_failure("distribution_unavailable", msg.clone(), false);
            InfraError::Validation(msg)
        })?;
        let request = request_for_form(&entry, form).map_err(|msg| {
            guard.record_failure("distribution_unavailable", msg.clone(), false);
            InfraError::Validation(msg)
        })?;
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
        let record =
            installed.map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;

        let mut instance_ids = Vec::new();
        if !is_upgrade {
            if let Some(id) = ensure_default_acp_instance(&provider, &entry, &driver)
                .await
                .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?
            {
                instance_ids.push(id);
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
        provider
            .probe_passive(instance_id)
            .await
            .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
    }
    guard.progress(1, Some(1), Some("健康复核完成".to_string()));

    // Zero-session capability handshake: a freshly installed runtime lights up its protocol
    // capability matrix through a bare `initialize`, so the user sees real capability truth
    // instead of「待探活确认」without any session being written into the agent's own history
    // (#405 AC3). Best effort on purpose — an agent that cannot answer must never fail an
    // install that already succeeded.
    for instance_id in &instance_ids {
        if let Err(error) = provider.handshake_capabilities(instance_id).await {
            tracing::warn!(
                action = "providers.runtime.capability_handshake_failed",
                instance_id = %instance_id,
                error = %error,
                "the lightweight capability handshake could not light up the matrix"
            );
        }
    }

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
            return Err(fail_stage_with_provider_error(&mut guard, &err));
        }

        let instances = provider
            .list_instances()
            .await
            .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
        let matching: Vec<_> = instances
            .into_iter()
            .filter(|inst| effective_runtime_driver(&inst.config) == driver)
            .collect();

        let mut affected = Vec::with_capacity(matching.len());
        for inst in &matching {
            affected.push(inst.config.instance_id.clone());
            if disable_instances && inst.config.enabled {
                provider
                    .set_instance_enabled(inst.instance_id(), false)
                    .await
                    .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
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
    provider
        .uninstall_runtime(&driver)
        .await
        .map_err(|error| fail_stage_with_provider_error(&mut guard, &error))?;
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
pub(crate) async fn install_acp_market_runtime(
    state: State<'_, AppState>,
    params: AcpRuntimeActionParams,
) -> RuntimeAppResult<TaskView> {
    let agent_id = params.agent_id.trim().to_string();
    if agent_id.is_empty() {
        return Err(AppError::Validation("ACP 代理 ID 不能为空".to_string()));
    }
    let preference = DistributionPreference::parse(params.distribution.as_deref())?;
    let source = resolve_market_source(&state).await?;
    let handle = spawn_install_or_upgrade_task(
        &state.runtime,
        state.provider_service.clone(),
        source.source,
        agent_id,
        preference,
        false,
    )?;
    task_view_from_handle(&state, handle)
}

/// Upgrades an existing app-managed ACP runtime in place via an ADR-0017
/// three-stage pipeline.
#[tauri::command]
pub(crate) async fn upgrade_acp_market_runtime(
    state: State<'_, AppState>,
    params: AcpRuntimeActionParams,
) -> RuntimeAppResult<TaskView> {
    let agent_id = params.agent_id.trim().to_string();
    if agent_id.is_empty() {
        return Err(AppError::Validation("ACP 代理 ID 不能为空".to_string()));
    }
    let preference = DistributionPreference::parse(params.distribution.as_deref())?;
    let source = resolve_market_source(&state).await?;
    let handle = spawn_install_or_upgrade_task(
        &state.runtime,
        state.provider_service.clone(),
        source.source,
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
