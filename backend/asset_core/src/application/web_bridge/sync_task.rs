//! 伴侣同步任务入口（#410 / ADR-0017）。
//!
//! 严格走 `spawn_pipeline_task` + 两个编译期常量阶段（`stages::COMPANION_DISPATCH` /
//! `stages::COMPANION_COLLECT`）+ `ctx.enter_stage` RAII 守卫。
//!
//! **无在线伴侣时秒级返回 `companion_offline` 结构化跳过摘要，绝不拉起任何浏览器。**

use super::protocol::{TaskResultRequest, TaskResultResponse};
use super::service::WebBridgeService;
use crate::backend::application::system::TaskView;
use crate::backend::application::{AppError, AppResult};
use crate::backend::infrastructure::error::InfraError;
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, StageStatus, TaskContext, TaskHandle, TaskKind,
    TaskOutput, TaskSpec,
};
use crate::backend::infrastructure::web_bridge::{
    CompanionSiteReport, CompanionSyncTask, CompanionTaskSettlement, CompanionTaskSettlementStatus,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::time::Duration;
use uuid::Uuid;

/// 等待伴侣回执的最长时间。
const SETTLEMENT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// 伴侣同步任务入参。
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct WebCompanionSyncParams {
    /// 限定站点；为空时下发全部已启用站点。
    #[serde(default)]
    pub site_ids: Vec<String>,
    /// 限定账号标识；为空表示不限。
    #[serde(default)]
    pub account_identifiers: Option<Vec<String>>,
    /// `"incremental"`（默认）或 `"full"`。
    #[serde(default)]
    pub mode: Option<String>,
}

/// 伴侣同步任务结果类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum WebCompanionSyncOutcome {
    Dispatched,
    CompanionOffline,
    NoEnabledSites,
    SettlementTimeout,
}

/// 伴侣同步任务结果。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct WebCompanionSyncResult {
    pub outcome: WebCompanionSyncOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_status: Option<CompanionTaskSettlementStatus>,
    #[serde(default)]
    pub site_reports: Vec<CompanionSiteReport>,
    #[serde(default)]
    pub site_ids: Vec<String>,
}

impl WebBridgeService {
    /// `/v1/ext/tasks/{task_id}/result` 结算入口（100% 经 `WebBridgeService` 校验与收口）。
    pub fn settle_web_companion_task(
        &self,
        task_id: &str,
        request: TaskResultRequest,
    ) -> AppResult<TaskResultResponse> {
        let trimmed_id = task_id.trim();
        if trimmed_id.is_empty() {
            return Err(AppError::Validation(
                "task_id must not be empty".to_string(),
            ));
        }
        let status = CompanionTaskSettlementStatus::parse(&request.status).ok_or_else(|| {
            AppError::Validation(format!(
                "invalid task settlement status `{}`; expected succeeded, partial, or failed",
                request.status.trim()
            ))
        })?;
        let settled = self.web_bridge.state().settle_task(
            trimmed_id,
            CompanionTaskSettlement {
                status,
                site_reports: request.site_reports,
            },
        );
        Ok(TaskResultResponse { settled })
    }

    /// 桌面端 / Engine 触发一次网页伴侣同步并直接返回 `TaskView` 快照。
    pub fn start_web_companion_sync_task_view(
        &self,
        params: WebCompanionSyncParams,
    ) -> AppResult<TaskView> {
        let handle = self.start_web_companion_sync_task(params)?;
        let snapshot = self
            .kernel
            .task_runtime()
            .get(handle.task_id())
            .ok_or_else(|| AppError::NotFound(format!("任务未找到: {}", handle.task_id())))?;
        Ok(TaskView::from_snapshot(&snapshot))
    }

    /// 桌面端 / Engine 触发一次网页伴侣同步。
    pub fn start_web_companion_sync_task(
        &self,
        params: WebCompanionSyncParams,
    ) -> AppResult<TaskHandle<WebCompanionSyncResult>> {
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::COMPANION_DISPATCH, "下发同步任务给在线伴侣扩展")
            .stage(stages::COMPANION_COLLECT, "等待伴侣回传并完成入库")
            .build();
        let spec = TaskSpec::global(
            TaskKind::WebCompanionSync,
            Some("web-companion-sync".to_string()),
        )
        .with_tenant_id("default")
        .with_title("同步网页伴侣账号")
        .with_conflict_policy(ConflictPolicy::Reject)
        .with_pipeline(pipeline);

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |ctx| async move {
                let dispatch_guard = ctx.enter_stage(stages::COMPANION_DISPATCH);
                let online = service
                    .has_online_web_companion()
                    .await
                    .map_err(|error| InfraError::external(error.to_string()))?;
                if !online {
                    return Ok(skipped_output(
                        &ctx,
                        dispatch_guard,
                        WebCompanionSyncOutcome::CompanionOffline,
                        "无在线伴侣扩展，已跳过本次同步",
                    ));
                }

                let config = service
                    .web_companion_sync_config()
                    .await
                    .map_err(|error| InfraError::external(error.to_string()))?;
                let enabled_set: BTreeSet<&str> =
                    config.enabled_sites.iter().map(String::as_str).collect();
                let site_ids: Vec<String> = if params.site_ids.is_empty() {
                    config.enabled_sites.clone()
                } else {
                    let mut seen = BTreeSet::new();
                    params
                        .site_ids
                        .iter()
                        .map(|value| value.trim())
                        .filter(|value| !value.is_empty() && enabled_set.contains(*value))
                        .filter(|value| seen.insert(*value))
                        .map(str::to_string)
                        .collect()
                };
                if site_ids.is_empty() {
                    return Ok(skipped_output(
                        &ctx,
                        dispatch_guard,
                        WebCompanionSyncOutcome::NoEnabledSites,
                        "没有已启用的网页对话适配器，已跳过本次同步",
                    ));
                }

                let task = CompanionSyncTask {
                    task_id: format!("companion-{}", Uuid::new_v4()),
                    site_ids: site_ids.clone(),
                    account_identifiers: params.account_identifiers.clone(),
                    mode: params
                        .mode
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| *value == "full")
                        .unwrap_or("incremental")
                        .to_string(),
                };
                let task_id = task.task_id.clone();
                let receiver = service.web_bridge.state().enqueue_task(task);
                drop(dispatch_guard);

                let mut collect_guard = ctx.enter_stage(stages::COMPANION_COLLECT);
                let cancellation = ctx.cancellation();
                tokio::select! {
                    _ = cancellation.cancelled() => {
                        service.web_bridge.state().cancel_task(&task_id);
                        collect_guard.finish_with_status(StageStatus::Canceled);
                        Err(InfraError::Cancelled("网页伴侣同步已取消".to_string()))
                    }
                    received = receiver => {
                        let settlement = received.ok();
                        let status = settlement.as_ref().map(|item| item.status);
                        let summary = match status {
                            Some(CompanionTaskSettlementStatus::Failed) => {
                                collect_guard.finish_with_status(StageStatus::Failed);
                                "网页伴侣同步失败"
                            }
                            Some(CompanionTaskSettlementStatus::Partial) => {
                                collect_guard.finish_with_status(StageStatus::PartialSuccess);
                                "网页伴侣同步部分完成"
                            }
                            Some(CompanionTaskSettlementStatus::Succeeded) => "网页伴侣同步完成",
                            None => {
                                collect_guard.finish_with_status(StageStatus::Failed);
                                "网页伴侣任务通道异常关闭"
                            }
                        };
                        Ok(TaskOutput::with_summary(
                            settlement_result(settlement, &task_id, site_ids),
                            summary,
                        ))
                    }
                    _ = tokio::time::sleep(SETTLEMENT_TIMEOUT) => {
                        service.web_bridge.state().cancel_task(&task_id);
                        collect_guard.finish_with_status(StageStatus::Failed);
                        Ok(TaskOutput::with_summary(
                            settlement_result(None, &task_id, site_ids),
                            "等待伴侣同步回执超时",
                        ))
                    }
                }
            })
            .map_err(AppError::from)
    }
}

fn skipped_output(
    ctx: &TaskContext,
    mut dispatch_guard: crate::backend::infrastructure::tasks::StageGuard,
    outcome: WebCompanionSyncOutcome,
    summary: &str,
) -> TaskOutput<WebCompanionSyncResult> {
    dispatch_guard.finish_with_status(StageStatus::Skipped);
    let mut collect_guard = ctx.enter_stage(stages::COMPANION_COLLECT);
    collect_guard.finish_with_status(StageStatus::Skipped);
    TaskOutput::with_summary(
        WebCompanionSyncResult {
            outcome,
            task_id: None,
            settlement_status: None,
            site_reports: Vec::new(),
            site_ids: Vec::new(),
        },
        summary,
    )
}

fn settlement_result(
    settlement: Option<CompanionTaskSettlement>,
    task_id: &str,
    site_ids: Vec<String>,
) -> WebCompanionSyncResult {
    match settlement {
        Some(settlement) => WebCompanionSyncResult {
            outcome: WebCompanionSyncOutcome::Dispatched,
            task_id: Some(task_id.to_string()),
            settlement_status: Some(settlement.status),
            site_reports: settlement.site_reports,
            site_ids,
        },
        None => WebCompanionSyncResult {
            outcome: WebCompanionSyncOutcome::SettlementTimeout,
            task_id: Some(task_id.to_string()),
            settlement_status: None,
            site_reports: Vec::new(),
            site_ids,
        },
    }
}
