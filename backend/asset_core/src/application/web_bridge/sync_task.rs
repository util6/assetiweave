//! 伴侣同步任务入口（#410 / ADR-0017）。
//!
//! 严格走 `spawn_pipeline_task` + 两个编译期常量阶段（`stages::COMPANION_DISPATCH` /
//! `stages::COMPANION_COLLECT`）+ `ctx.enter_stage` RAII 守卫。
//!
//! **无在线伴侣时秒级返回 `companion_offline` 结构化跳过摘要，绝不拉起任何浏览器。**

use crate::backend::application::{AppResult, AppService};
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, StageStatus, TaskHandle, TaskKind, TaskOutput,
    TaskSpec,
};
use crate::backend::infrastructure::web_bridge::{
    CompanionSiteReport, CompanionSyncTask, CompanionTaskSettlement,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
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

/// 伴侣同步任务结果。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
pub struct WebCompanionSyncResult {
    /// `dispatched` / `companion_offline` / `settlement_timeout`。
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settlement_status: Option<String>,
    #[serde(default)]
    pub site_reports: Vec<CompanionSiteReport>,
    #[serde(default)]
    pub site_ids: Vec<String>,
}

impl AppService {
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
        .with_tenant_id(self.tenant_id())
        .with_title("同步网页伴侣账号")
        .with_conflict_policy(ConflictPolicy::Reject)
        .with_pipeline(pipeline);

        let service = self.clone();
        self.spawn_pipeline_task(spec, move |ctx| async move {
            let mut dispatch_guard = ctx.enter_stage(stages::COMPANION_DISPATCH);
            let online = service.has_online_web_companion().await.map_err(|error| {
                crate::backend::infrastructure::error::InfraError::external(error.to_string())
            })?;
            if !online {
                dispatch_guard.finish_with_status(StageStatus::Skipped);
                let mut collect_guard = ctx.enter_stage(stages::COMPANION_COLLECT);
                collect_guard.finish_with_status(StageStatus::Skipped);
                return Ok(TaskOutput::with_summary(
                    WebCompanionSyncResult {
                        outcome: "companion_offline".to_string(),
                        task_id: None,
                        settlement_status: None,
                        site_reports: Vec::new(),
                        site_ids: Vec::new(),
                    },
                    "无在线伴侣扩展，已跳过本次同步",
                ));
            }

            let config = service.web_companion_sync_config().await.map_err(|error| {
                crate::backend::infrastructure::error::InfraError::external(error.to_string())
            })?;
            let site_ids: Vec<String> = if params.site_ids.is_empty() {
                config.enabled_sites.clone()
            } else {
                params
                    .site_ids
                    .iter()
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
                    .collect()
            };
            if site_ids.is_empty() {
                dispatch_guard.finish_with_status(StageStatus::Skipped);
                let mut collect_guard = ctx.enter_stage(stages::COMPANION_COLLECT);
                collect_guard.finish_with_status(StageStatus::Skipped);
                return Ok(TaskOutput::with_summary(
                    WebCompanionSyncResult {
                        outcome: "no_enabled_sites".to_string(),
                        task_id: None,
                        settlement_status: None,
                        site_reports: Vec::new(),
                        site_ids: Vec::new(),
                    },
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
            let receiver = service.runtime.web_bridge_state().enqueue_task(task);
            drop(dispatch_guard);

            let _collect_guard = ctx.enter_stage(stages::COMPANION_COLLECT);
            let settlement = tokio::time::timeout(SETTLEMENT_TIMEOUT, receiver)
                .await
                .ok()
                .and_then(|value| value.ok());
            Ok(TaskOutput::with_summary(
                settlement_result(settlement, &task_id, site_ids),
                "网页伴侣同步完成",
            ))
        })
    }
}

fn settlement_result(
    settlement: Option<CompanionTaskSettlement>,
    task_id: &str,
    site_ids: Vec<String>,
) -> WebCompanionSyncResult {
    match settlement {
        Some(settlement) => WebCompanionSyncResult {
            outcome: "dispatched".to_string(),
            task_id: Some(task_id.to_string()),
            settlement_status: Some(settlement.status),
            site_reports: settlement.site_reports,
            site_ids,
        },
        None => WebCompanionSyncResult {
            outcome: "settlement_timeout".to_string(),
            task_id: Some(task_id.to_string()),
            settlement_status: None,
            site_reports: Vec::new(),
            site_ids,
        },
    }
}
