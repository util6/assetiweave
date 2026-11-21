use super::usage_dto::{
    UsageDashboardDto, UsageDashboardFilter, UsageScanOptions, UsageScanStatusDto,
};
use crate::backend::application::prelude::*;
use crate::backend::domain::conversations::pricing::is_dirty_model_name;
use crate::backend::infrastructure::tasks::{
    stages, InfraError, PipelineDescriptor, StageStatus, TaskCapabilities, TaskFailure, TaskFilter,
    TaskHandle, TaskKind, TaskOutcome, TaskOutput, TaskSkippedGroup, TaskSpec,
};
use crate::backend::{
    domain::conversations::{ConversationAdapter, ConversationSource},
    infrastructure::conversations::{
        adapter_supports_usage, read_external_adapter_usage_with_settings,
    },
    store::conversations::{
        aggregate_usage_daily_rows, get_distinct_usage_provider_models_sqlx,
        load_session_project_paths_sqlx, load_usage_scan_status_sqlx, min_usage_date,
        query_usage_dashboard_sqlx, replace_usage_daily_for_source_since_sqlx,
        set_pricing_metadata_sqlx,
    },
};
use chrono::{Local, Utc};
use serde_json::{json, Value};

impl AppService {
    /// 用量统计扫描流水线骨架（阶段 id 全部来自 `stages::*` 编译期常量）。
    fn usage_scan_pipeline() -> PipelineDescriptor {
        PipelineDescriptor::builder()
            .stage(stages::PREPARE_SOURCES, "检索匹配会话数据源")
            .stage(stages::COLLECT_USAGE, "采集并解码用量记录")
            .stage(stages::PERSIST_DAILY, "按日汇总并事务覆盖落库")
            .stage(stages::RESOLVE_PRICING, "按需补齐新模型参考价")
            .build()
    }

    /// 启动任务中心全量托管的用量统计扫描任务。
    pub fn start_conversation_usage_scan(
        &self,
        options: UsageScanOptions,
    ) -> AppResult<TaskHandle<Value>> {
        let tenant_id = self.tenant_id().to_string();
        let source_key = options
            .source_id
            .clone()
            .unwrap_or_else(|| "all".to_string());
        let spec = TaskSpec::new(
            TaskKind::ConversationUsageScan,
            Some(format!("{tenant_id}:conversation_usage_scan:{source_key}")),
        )
        .with_tenant_id(tenant_id.clone())
        .with_title("用量统计扫描")
        .with_capabilities(TaskCapabilities {
            cancellable: true,
            retryable: false,
            clearable: true,
        })
        .with_conflict_key(format!("{tenant_id}:conversation_usage_scan"))
        .with_pipeline(Self::usage_scan_pipeline());

        let service = self.clone();
        self.spawn_pipeline_task(spec, move |cx| async move {
            let cancellation = cx.cancellation();
            let task_id = cx.task_id().to_string();
            let progress_handle = cx.progress();
            // 逐源进度写回任务快照（来源维度），任务中心据此展示「第 N/M 个来源」。
            let mut on_progress = move |completed: usize,
                                        total: usize,
                                        current_source_name: Option<String>,
                                        _rows: usize| {
                let note = current_source_name
                    .filter(|name| !name.is_empty())
                    .map(|name| format!("正在扫描 {name}"));
                progress_handle.progress(
                    completed as u64,
                    Some(total.max(1) as u64),
                    note.as_deref(),
                );
            };
            let result = service
                .scan_conversation_usage_with_control(
                    options,
                    Some(&cancellation),
                    Some(&task_id),
                    &mut on_progress,
                )
                .await
                .map_err(InfraError::external)?;
            let summary = format!(
                "用量扫描完成：共 {} 个来源（{} 个失败），聚合 {} 行按日用量（最早 {}）",
                result["total_sources"],
                result["failed_sources"],
                result["aggregated_rows"],
                result["min_date"].as_str().unwrap_or("-")
            );
            Ok(TaskOutput::with_summary(result, summary))
        })
    }

    pub async fn get_conversation_usage_dashboard(
        &self,
        filter: UsageDashboardFilter,
    ) -> AppResult<UsageDashboardDto> {
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        let mut dashboard = query_usage_dashboard_sqlx(pool, tenant_id, &filter).await?;
        dashboard.scan_status.active_scan_task_id = self.active_usage_scan_task_id(tenant_id);
        Ok(dashboard)
    }

    pub async fn get_conversation_usage_scan_status(&self) -> AppResult<UsageScanStatusDto> {
        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        let mut status = load_usage_scan_status_sqlx(pool, tenant_id).await?;
        status.active_scan_task_id = self.active_usage_scan_task_id(tenant_id);
        Ok(status)
    }

    /// 当前租户正在运行的用量扫描任务 id（供前端恢复运行态）。
    fn active_usage_scan_task_id(&self, tenant_id: &str) -> Option<String> {
        self.runtime
            .task_runtime()
            .list_for_tenant(
                tenant_id,
                TaskFilter {
                    kind: Some(TaskKind::ConversationUsageScan),
                    active_only: true,
                    ..Default::default()
                },
            )
            .into_iter()
            .next()
            .map(|snapshot| snapshot.task_id)
    }

    pub async fn scan_conversation_usage_with_control<F>(
        &self,
        options: UsageScanOptions,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        task_id: Option<&str>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, usize) + Send,
    {
        if let Some(token) = cancellation {
            if token.is_cancelled() {
                return Err(AppError::Cancelled("usage scan cancelled".to_string()));
            }
        }

        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        let settings = self.app_settings_value();
        // 宿主日志窗口按本机本地日历归属日期；与看板本地日期口径一致。
        let tz_offset_minutes = Local::now().offset().local_minus_utc() / 60;

        let task_runtime = self.runtime.task_runtime();
        if let Some(tid) = task_id {
            // 托管流水线在提交时已前置声明阶段骨架，此处仅补齐外部注册路径的阶段名称。
            let already_declared = task_runtime
                .get(tid)
                .is_some_and(|snapshot| !snapshot.stages.is_empty());
            if !already_declared {
                let _ =
                    task_runtime.set_stages(tid, Self::usage_scan_pipeline().to_initial_stages());
            }
        }

        let task_ctx = task_id.and_then(|tid| task_runtime.task_context(tid).ok());

        // Stage 1: 发现与匹配数据源
        let (target_sources, adapter_map) = {
            let stage_guard = task_ctx
                .as_ref()
                .map(|ctx| ctx.enter_stage(stages::PREPARE_SOURCES));
            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "find_sources",
                    Some("正在扫描启用的对话数据源与适配器".to_string()),
                    None,
                    None,
                );
            }

            let all_sources = super::conversation_sources::list_sources(pool, tenant_id)
                .await
                .map_err(|e| {
                    AppError::Storage(format!("failed to list conversation sources: {e}"))
                })?;

            let matching_sources: Vec<ConversationSource> = all_sources
                .into_iter()
                .filter(|s| s.enabled)
                .filter(|s| options.source_id.as_deref().is_none_or(|id| id == s.id))
                .filter(|s| {
                    options
                        .adapter_id
                        .as_deref()
                        .is_none_or(|id| id == s.adapter_id)
                })
                .collect();

            let all_adapters = super::conversation_storage::list_adapters(pool, tenant_id)
                .await
                .map_err(|e| {
                    AppError::Storage(format!("failed to list conversation adapters: {e}"))
                })?;

            let adapter_map: std::collections::HashMap<String, ConversationAdapter> = all_adapters
                .into_iter()
                .map(|a| (a.id.clone(), a))
                .collect();

            let target_sources: Vec<ConversationSource> = matching_sources
                .into_iter()
                .filter(|s| {
                    if let Some(adapter) = adapter_map.get(&s.adapter_id) {
                        adapter_supports_usage(adapter)
                    } else {
                        false
                    }
                })
                .collect();

            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "match_complete",
                    Some(format!(
                        "共发现 {} 个支持用量统计的就绪数据源",
                        target_sources.len()
                    )),
                    None,
                    None,
                );
            }

            (target_sources, adapter_map)
        };

        let total_sources = target_sources.len();
        let mut aggregated_rows = 0usize;
        let mut completed_source_count = 0usize;
        let mut successful_source_count = 0usize;
        let mut source_failures: Vec<TaskFailure> = Vec::new();
        let mut earliest_usage_date: Option<String> = None;

        // Stage 2 & Stage 3: 采集解码与按日汇总落库
        for source in &target_sources {
            if let Some(token) = cancellation {
                if token.is_cancelled() {
                    return Err(AppError::Cancelled("usage scan cancelled".to_string()));
                }
            }

            on_progress(
                completed_source_count,
                total_sources,
                Some(source.name.clone()),
                aggregated_rows,
            );

            let adapter = match adapter_map.get(&source.adapter_id) {
                Some(a) => a,
                None => continue,
            };

            // 单一刷新路径：不做游标续读，每次都在宿主日志窗口内重新读取。
            let scan_result = {
                let stage_guard = task_ctx
                    .as_ref()
                    .map(|ctx| ctx.enter_stage(stages::COLLECT_USAGE));
                if let Some(ref guard) = stage_guard {
                    guard.record_step(
                        "read_external",
                        Some(format!("正在读取并解码数据源【{}】的用量事件", source.name)),
                        None,
                        None,
                    );
                }
                read_external_adapter_usage_with_settings(adapter, source, None, &settings).await
            };

            let now = Utc::now().to_rfc3339();
            match scan_result {
                Ok(run_result) => {
                    let stage_guard = task_ctx
                        .as_ref()
                        .map(|ctx| ctx.enter_stage(stages::PERSIST_DAILY));

                    let session_ids: Vec<String> = run_result
                        .usage_events
                        .iter()
                        .filter_map(|event| event.session_id.clone())
                        .collect();
                    let session_projects =
                        load_session_project_paths_sqlx(pool, tenant_id, &source.id, &session_ids)
                            .await
                            .unwrap_or_default();

                    let rows = aggregate_usage_daily_rows(
                        tenant_id,
                        &source.id,
                        &source.adapter_id,
                        &run_result.usage_events,
                        &session_projects,
                        tz_offset_minutes,
                    );

                    if let Some(min_date) = min_usage_date(&rows) {
                        let written = replace_usage_daily_for_source_since_sqlx(
                            pool, tenant_id, &source.id, &min_date, &rows,
                        )
                        .await?;
                        aggregated_rows += written as usize;

                        if earliest_usage_date
                            .as_ref()
                            .is_none_or(|current| &min_date < current)
                        {
                            earliest_usage_date = Some(min_date.clone());
                        }

                        if let Some(ref guard) = stage_guard {
                            guard.record_step(
                                "persist_daily",
                                Some(format!(
                                    "数据源【{}】覆盖写入 {} 行按日汇总（最早 {}）",
                                    source.name, written, min_date
                                )),
                                None,
                                None,
                            );
                        }
                    }

                    successful_source_count += 1;
                }
                Err(err) => {
                    tracing::error!(
                        action = "conversation.usage.scan",
                        source_id = %source.id,
                        error = %err,
                        "数据源用量扫描失败"
                    );

                    source_failures.push(TaskFailure {
                        code: "usage_source_read_failed".to_string(),
                        message: format!("数据源【{}】读取用量失败：{err}", source.name),
                        stage: stages::COLLECT_USAGE.to_string(),
                        identity: Some(source.id.clone()),
                        retryable: true,
                        path: None,
                        timestamp: now.clone(),
                    });
                }
            }

            completed_source_count += 1;
            on_progress(
                completed_source_count,
                total_sources,
                Some(source.name.clone()),
                aggregated_rows,
            );
        }

        let failed_source_count = source_failures.len();

        if successful_source_count > 0 {
            let _ = set_pricing_metadata_sqlx(
                pool,
                tenant_id,
                "last_usage_scan_at",
                &Utc::now().to_rfc3339(),
            )
            .await;
        }

        // 单源读取失败必须成为当前阶段的可见故障，而不是被静默吞掉。
        if let Some(tid) = task_id {
            if failed_source_count > 0 {
                let collect_status = if successful_source_count > 0 {
                    StageStatus::PartialSuccess
                } else {
                    StageStatus::Failed
                };
                let _ = task_runtime.finish_stage(
                    tid,
                    stages::COLLECT_USAGE,
                    collect_status,
                    Vec::new(),
                    source_failures.clone(),
                    Vec::new(),
                );
            }

            if total_sources > 0 && successful_source_count == 0 {
                // 没有任何来源可入库时，不去假装“持久化”阶段仍在运行。
                let _ = task_runtime.finish_stage(
                    tid,
                    stages::PERSIST_DAILY,
                    StageStatus::Skipped,
                    Vec::new(),
                    Vec::new(),
                    vec![TaskSkippedGroup {
                        reason_code: "no_successful_sources".to_string(),
                        count: total_sources as u64,
                        samples: source_failures
                            .iter()
                            .filter_map(|failure| failure.identity.clone())
                            .take(5)
                            .collect(),
                    }],
                );
            }
        }

        // Stage 4: 发现本地未定价的新模型时，按需补齐参考价（bundled → local → JSON → 冷却期外远端）
        let newly_priced_models_count = {
            let stage_guard = task_ctx
                .as_ref()
                .map(|ctx| ctx.enter_stage(stages::RESOLVE_PRICING));
            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "resolve_new_models",
                    Some("正在为本地未定价的新模型按需补齐参考价".to_string()),
                    None,
                    None,
                );
            }

            let targets: Vec<(String, String)> =
                get_distinct_usage_provider_models_sqlx(pool, tenant_id)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|info| !is_dirty_model_name(&info.model))
                    .map(|info| (info.provider, info.model))
                    .collect();

            let priced = self.ensure_models_priced(&targets).await.unwrap_or(0);

            if let Some(ref guard) = stage_guard {
                guard.record_step(
                    "pricing_ready",
                    Some(format!("新模型查价完成：补齐 {priced} 款底座参考价")),
                    None,
                    None,
                );
            }

            priced
        };

        if let Some(ctx) = task_ctx.as_ref() {
            if failed_source_count == 0 && successful_source_count == 0 {
                // 所有来源都因缺少可用适配器被跳过：既不是成功也不是失败。
                ctx.set_outcome(
                    TaskOutcome::PartialSuccess,
                    Some(format!(
                        "没有可扫描的数据源（{total_sources} 个来源缺少可用适配器）"
                    )),
                    None,
                );
            } else if failed_source_count == 0 {
                ctx.set_outcome(
                    TaskOutcome::Success,
                    Some(format!(
                        "成功扫描 {successful_source_count} 个数据源，聚合 {aggregated_rows} 行按日用量"
                    )),
                    None,
                );
            } else if successful_source_count > 0 {
                ctx.set_outcome(
                    TaskOutcome::PartialSuccess,
                    Some(format!(
                        "扫描完成 {successful_source_count} 个数据源，聚合 {aggregated_rows} 行按日用量；{failed_source_count} 个数据源读取失败"
                    )),
                    Some(failure_summary(&source_failures)),
                );
            } else {
                ctx.set_outcome(
                    TaskOutcome::Failure,
                    None,
                    Some(failure_summary(&source_failures)),
                );
            }
        }

        if total_sources > 0 && successful_source_count == 0 && failed_source_count > 0 {
            return Err(AppError::External(format!(
                "所有数据源用量扫描均失败（{failed_source_count} 个）"
            )));
        }

        Ok(json!({
            "total_sources": total_sources,
            "completed_sources": completed_source_count,
            "successful_sources": successful_source_count,
            "failed_sources": failed_source_count,
            "aggregated_rows": aggregated_rows,
            "newly_priced_models_count": newly_priced_models_count,
            "min_date": earliest_usage_date,
        }))
    }
}

fn failure_summary(failures: &[TaskFailure]) -> String {
    let names: Vec<&str> = failures
        .iter()
        .map(|failure| failure.identity.as_deref().unwrap_or("unknown-source"))
        .collect();
    format!("{} 个数据源读取失败：{}", failures.len(), names.join("、"))
}

#[cfg(test)]
#[path = "conversation_usage_tests.rs"]
mod tests;
