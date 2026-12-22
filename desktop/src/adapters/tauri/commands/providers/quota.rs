//! 账号配额与余额感知命令面 (#419)。
//!
//! 读命令 `list_account_usage_sources` 是纯缓存投影（零子进程、零上游请求），因此打开
//! 一级「账号」工作区本身不产生任何配额查询。
//!
//! 两条写命令都经 ADR-0017 两阶段后台流水线执行，绝不阻塞 UI：
//! - `refresh_account_usage_sources`：进入页面触发的**自动**批量刷新，冷却窗口内直接
//!   跳过；`ManualOnly` 账号由控制面与适配器接缝双重拒绝，上游调用次数严格为 0。
//! - `refresh_account_usage_source`：用户在单账号上显式点击「刷新配额」，唯一允许
//!   触达 `ManualOnly` 账号上游的路径。
//!
//! 两条命令都不发射任何私有事件轨道：写控制面专库后由既有的 `ProviderPump`
//! `PRAGMA data_version` 门铃发现变化并发射 `providers` 域失效。

use asset_service::AppService;
use std::sync::Arc;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, InfraError, InfraResult, PipelineDescriptor, TaskKind,
    TaskOutput, TaskSpec,
};
use agent_providers::UsageRefreshTrigger;
use agent_providers::{ProviderInstanceId, ProviderService, UsageRefreshReport, UsageSource};

use super::check::task_view_from_handle;

/// 配额快照读路径：纯缓存，绝不触发任何上游请求。
#[tauri::command]
pub(crate) async fn list_account_usage_sources(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<UsageSource>> {
    state
        .provider_service
        .usage_sources()
        .await
        .map_err(|error| AppError::External(error.user_message()))
}

/// 进入页面触发的自动批量刷新（带冷却，`ManualOnly` 恒定跳过）。
#[tauri::command]
pub(crate) fn refresh_account_usage_sources(
    state: State<'_, AppState>,
) -> RuntimeAppResult<TaskView> {
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);

    let pipeline = PipelineDescriptor::builder()
        .stage(stages::ACCOUNT_QUOTA_PLAN, "裁决可自动刷新的账号")
        .stage(stages::ACCOUNT_QUOTA_FETCH, "拉取配额与余额快照")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some("account_quota:auto".to_string()),
    )
    .with_title("账号配额自动刷新")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx| async move {
        let report = run_auto_refresh(provider, cx).await?;
        Ok(TaskOutput::with_summary(
            refresh_summary(&report),
            "账号配额自动刷新完成",
        ))
    })?;
    task_view_from_handle(&state, handle)
}

/// 单账号显式手动刷新：唯一允许读取 `ManualOnly` 账号配额的路径。
#[tauri::command]
pub(crate) fn refresh_account_usage_source(
    state: State<'_, AppState>,
    params: super::check::ProviderInstanceParams,
) -> RuntimeAppResult<TaskView> {
    let instance_id = ProviderInstanceId::parse(&params.instance_id)
        .map_err(|error| AppError::Validation(error.to_string()))?;
    let provider = state.provider_service.clone();
    let service = AppService::from_runtime(&state.runtime);

    let pipeline = PipelineDescriptor::builder()
        .stage(stages::ACCOUNT_QUOTA_PLAN, "确认账号允许手动刷新")
        .stage(stages::ACCOUNT_QUOTA_FETCH, "拉取配额与余额快照")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("account_quota:{}", instance_id)),
    )
    .with_title("刷新账号配额")
    .with_pipeline(pipeline);

    let handle = service.spawn_pipeline_task(spec, move |cx| async move {
        let source = run_manual_refresh(provider, instance_id, cx).await?;
        Ok(TaskOutput::with_summary(
            serde_json::json!({
                "instanceId": source.instance_id.as_str(),
                "quotaMode": source.quota_mode,
                "refreshPolicy": source.refresh_policy,
                "windowCount": source.windows.len(),
                "balanceCount": source.balances.len(),
            }),
            "账号配额刷新完成",
        ))
    })?;
    task_view_from_handle(&state, handle)
}

async fn run_auto_refresh(
    provider: Arc<ProviderService>,
    cx: TaskContext,
) -> InfraResult<UsageRefreshReport> {
    {
        let guard = cx.enter_stage(stages::ACCOUNT_QUOTA_PLAN);
        guard.progress(0, Some(1), Some("裁决可自动刷新的账号".to_string()));
        guard.progress(1, Some(1), Some("裁决完成".to_string()));
    }
    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("账号配额刷新已取消".to_string()));
    }
    let mut guard = cx.enter_stage(stages::ACCOUNT_QUOTA_FETCH);
    match provider.refresh_usage_sources_auto(None).await {
        Ok(report) => Ok(report),
        Err(error) => {
            let message = error.user_message();
            guard.record_failure("account_quota_fetch", message.clone(), true);
            Err(InfraError::external(message))
        }
    }
}

async fn run_manual_refresh(
    provider: Arc<ProviderService>,
    instance_id: ProviderInstanceId,
    cx: TaskContext,
) -> InfraResult<UsageSource> {
    {
        let guard = cx.enter_stage(stages::ACCOUNT_QUOTA_PLAN);
        guard.progress(0, Some(1), Some("确认账号允许手动刷新".to_string()));
        guard.progress(1, Some(1), Some("确认完成".to_string()));
    }
    if cx.is_cancelled() {
        return Err(InfraError::Cancelled("账号配额刷新已取消".to_string()));
    }
    let mut guard = cx.enter_stage(stages::ACCOUNT_QUOTA_FETCH);
    match provider
        .refresh_usage_source(&instance_id, UsageRefreshTrigger::Manual)
        .await
    {
        Ok(agent_providers::UsageRefreshOutcome::Refreshed(source)) => Ok(source),
        Ok(agent_providers::UsageRefreshOutcome::SkippedManualOnly) => Err(InfraError::external(
            "该账号的配额只允许手动刷新。".to_string(),
        )),
        Ok(agent_providers::UsageRefreshOutcome::SkippedCooldown) => {
            Err(InfraError::external("配额缓存仍在冷却窗口内。".to_string()))
        }
        Err(error) => {
            let message = error.user_message();
            guard.record_failure("account_quota_fetch", message.clone(), true);
            Err(InfraError::external(message))
        }
    }
}

fn refresh_summary(report: &UsageRefreshReport) -> serde_json::Value {
    serde_json::json!({
        "refreshed": report.refreshed.len(),
        "skippedManualOnly": report.skipped_manual_only.len(),
        "skippedCooldown": report.skipped_cooldown.len(),
        "failed": report.failed.len(),
    })
}
