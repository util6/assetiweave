use super::conversation_adapters::conversation_storage_error;
use super::conversation_sync_outcome::{apply_sync_task_outcome, diagnose_sync};
use super::conversation_sync_support::*;
use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::conversations::pricing::canonical_base_model;
use crate::backend::infrastructure::tasks::{
    stages, StageStatus, TaskActivity, TaskFailure, TaskStage,
};
use crate::backend::store::{upsert_auto_bindings_sqlx, AutoBindingInput, AutoBindingWriteMode};
use serde_json::{json, Value};

/// Whether the caller explicitly asked for a specific source or adapter.
///
/// An explicit target that matches nothing is a real miss; no filter at all is
/// just "nothing installed yet" and must degrade to a no-op (#196).
fn has_explicit_target(params: &ConversationSyncParams) -> bool {
    params.source_id.is_some() || params.adapter_id.is_some()
}

/// Human-readable description of the explicit target for the NotFound message.
fn describe_explicit_target(params: &ConversationSyncParams) -> String {
    match (params.adapter_id.as_deref(), params.source_id.as_deref()) {
        (Some(adapter_id), _) => format!("adapter '{adapter_id}'"),
        (None, Some(source_id)) => format!("source '{source_id}'"),
        (None, None) => "the requested target".to_string(),
    }
}

/// 从单源同步结果里按记录前缀还原本次真正落库的会话主键。
fn collect_synced_session_ids_with_prefix(results: &[Value], prefix: &str) -> Vec<String> {
    let mut ids = std::collections::BTreeSet::new();
    for item in results {
        let Some(source_id) = item.get("source_id").and_then(Value::as_str) else {
            continue;
        };
        let Some(external_ids) = item.get("succeeded_external_ids").and_then(Value::as_array)
        else {
            continue;
        };
        for external_id in external_ids.iter().filter_map(Value::as_str) {
            ids.insert(crate::backend::domain::stable_id(
                prefix,
                &[source_id, external_id],
            ));
        }
    }
    ids.into_iter().collect()
}

/// 仅内部可见的同步编排选项（#422）。
///
/// **绝不能**变成 `ConversationSyncParams` 的字段：那个结构体的字段集合就是
/// Engine RPC `conversation.sync` 的 JSON Schema（`additionalProperties: false`），
/// 加字段等于对外契约变更。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ConversationSyncOptions {
    /// 跳过收尾的 8 秒按需联网查价（CLI `conversation list` 前置轻量同步用）。
    pub skip_price_lookup: bool,
}

impl AppService {
    pub async fn sync_conversations_with_control<F>(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        task_id: Option<&str>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.sync_conversations_with_control_and_options(
            params,
            cancellation,
            task_id,
            on_progress,
            ConversationSyncOptions::default(),
        )
        .await
    }

    /// `sync_conversations_with_control` 的唯一实现，额外接受内部编排选项。
    ///
    /// 显式 `aiwc conversation sync` 走默认选项（`skip_price_lookup = false`），
    /// 查价行为 100% 不变；只有 CLI `conversation list` 前置同步会置 true。
    pub(crate) async fn sync_conversations_with_control_and_options<F>(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        task_id: Option<&str>,
        on_progress: &mut F,
        options: ConversationSyncOptions,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        ensure_conversation_sync_not_cancelled(cancellation)?;
        let record_kind = normalize_sync_record_kind(params.record_kind.as_deref())?;
        let settings = self.app_settings_value();
        let adapters = super::conversation_storage::list_adapters(self.db.pool(), self.tenant_id())
            .await
            .map_err(conversation_storage_error)?;
        let adapter_map: std::collections::BTreeMap<String, ConversationAdapter> = adapters
            .into_iter()
            .map(|adapter| (adapter.id.clone(), adapter))
            .collect();
        let enablement = self.load_plugin_enablement().await?;
        let mut skipped = Vec::new();
        let mut matched_any_source = false;
        let sources = super::conversation_streams::list_sources(self.db.pool(), self.tenant_id())
            .await
            .map_err(conversation_storage_error)?
            .into_iter()
            .filter(|source| params.source_id.as_deref().is_none_or(|id| id == source.id))
            .filter(|source| {
                params
                    .adapter_id
                    .as_deref()
                    .is_none_or(|id| id == source.adapter_id)
            })
            .filter(|source| {
                sync_source_matches_record_kind(
                    adapter_map.get(&source.adapter_id),
                    &source.adapter_id,
                    record_kind,
                )
            })
            .filter_map(|source| {
                matched_any_source = true;
                // Participation is the user's `plugin_enablements` declaration,
                // never the legacy `conversation_streams.enabled` column. A declared
                // plugin whose disk directory is missing/corrupt is reported as an
                // "unavailable" skip instead of being silently dropped or flipping
                // the declaration back to 0.
                match enablement
                    .skip_for_source(&source.adapter_id, adapter_map.get(&source.adapter_id))
                {
                    Some(reason) => {
                        skipped.push(reason.to_value(&source.id, &source.adapter_id));
                        None
                    }
                    None => Some(source),
                }
            })
            .collect::<Vec<_>>();
        if sources.is_empty()
            && has_explicit_target(&params)
            && skipped.is_empty()
            && matched_any_source
        {
            // An explicitly requested source/adapter that matches nothing is a real
            // miss. With no filter at all the user simply has no adapter installed
            // yet (#196 stopped shipping built-in adapters), so sync is a no-op.
            return Err(AppError::NotFound(
                "no matching conversation sources".to_string(),
            ));
        }

        // #349: classify the run against adapters matching the requested
        // `--adapter` / `record_kind` scope so an empty web or filtered run is
        // never masked by unrelated enabled adapters.
        let diagnostics = diagnose_sync(
            filter_target_adapters(
                adapter_map.values(),
                params.adapter_id.as_deref(),
                record_kind,
            ),
            &enablement,
            &skipped,
        );
        let empty_run = diagnostics.outcome.is_empty_run();

        let mut adapter_groups: std::collections::BTreeMap<String, Vec<ConversationStream>> =
            std::collections::BTreeMap::new();
        for source in sources {
            adapter_groups
                .entry(source.adapter_id.clone())
                .or_default()
                .push(source);
        }

        let task_runtime = self.runtime.task_runtime();
        if let Some(task_id) = task_id {
            let is_single_adapter = adapter_groups.len() == 1;
            let mut stages = Vec::new();
            for adapter_id in adapter_groups.keys() {
                let prefix = if is_single_adapter {
                    String::new()
                } else {
                    format!("[{adapter_id}] ")
                };
                stages.push(TaskStage {
                    id: format!("adapter:{adapter_id}:scan"),
                    name: format!("{prefix}扫描待更新会话"),
                    status: StageStatus::Pending,
                    started_at: None,
                    finished_at: None,
                    duration_ms: None,
                    progress: None,
                    current_activities: Vec::new(),
                    metrics: Vec::new(),
                    failures: Vec::new(),
                    skipped: Vec::new(),
                    agent_session_ref: None,
                    steps: Vec::new(),
                    metadata: None,
                });
                stages.push(TaskStage {
                    id: format!("adapter:{adapter_id}:sync"),
                    name: format!("{prefix}解析与同步会话记录"),
                    status: StageStatus::Pending,
                    started_at: None,
                    finished_at: None,
                    duration_ms: None,
                    progress: None,
                    current_activities: Vec::new(),
                    metrics: Vec::new(),
                    failures: Vec::new(),
                    skipped: Vec::new(),
                    agent_session_ref: None,
                    steps: Vec::new(),
                    metadata: None,
                });
                stages.push(TaskStage {
                    id: format!("adapter:{adapter_id}:persist"),
                    name: format!("{prefix}会话事实入库"),
                    status: StageStatus::Pending,
                    started_at: None,
                    finished_at: None,
                    duration_ms: None,
                    progress: None,
                    current_activities: Vec::new(),
                    metrics: Vec::new(),
                    failures: Vec::new(),
                    skipped: Vec::new(),
                    agent_session_ref: None,
                    steps: Vec::new(),
                    metadata: None,
                });
            }
            if !params.dry_run && !empty_run && !options.skip_price_lookup {
                // 收尾的按需查价是同步的最后一个阶段，必须在任务描述符里显式声明，
                // 否则 Task Center 会在它仍运行时显示全部阶段已完成。
                stages.push(TaskStage {
                    id: stages::PRICE_USAGE_MODELS.into(),
                    name: "补齐新模型参考价".into(),
                    status: StageStatus::Pending,
                    started_at: None,
                    finished_at: None,
                    duration_ms: None,
                    progress: None,
                    current_activities: Vec::new(),
                    metrics: Vec::new(),
                    failures: Vec::new(),
                    skipped: Vec::new(),
                    agent_session_ref: None,
                    steps: Vec::new(),
                    metadata: None,
                });
            }
            if !stages.is_empty() {
                let _ = task_runtime.set_stages(task_id, stages);
            }
        }

        let total_source_count = adapter_groups.values().map(|g| g.len()).sum::<usize>();
        let completed_source_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let completed_adapter_ids =
            std::sync::Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let on_progress_mutex = std::sync::Arc::new(tokio::sync::Mutex::new(on_progress));
        {
            let mut lock = on_progress_mutex.lock().await;
            (**lock)(0, total_source_count, None, &[]);
        }

        let semaphore = std::sync::Arc::new(tokio::sync::Semaphore::new(4));
        let mut group_futures = Vec::new();

        for (adapter_id, group_sources) in adapter_groups {
            let semaphore = semaphore.clone();
            let completed_source_count = completed_source_count.clone();
            let completed_adapter_ids = completed_adapter_ids.clone();
            let on_progress_mutex = on_progress_mutex.clone();
            let params = &params;
            let settings = &settings;
            let task_runtime = task_runtime.clone();

            group_futures.push(async move {
                let _permit = semaphore
                    .acquire()
                    .await
                    .map_err(|_| AppError::Cancelled("同步并发信号量已关闭".to_string()))?;

                ensure_conversation_sync_not_cancelled(cancellation)?;
                let scan_stage_id = format!("adapter:{adapter_id}:scan");
                let sync_stage_id = format!("adapter:{adapter_id}:sync");
                let persist_stage_id = format!("adapter:{adapter_id}:persist");

                let task_ctx = task_id.and_then(|tid| task_runtime.task_context(tid).ok());

                if let Some(ref ctx) = task_ctx {
                    let scan_guard = ctx.enter_stage(&scan_stage_id);
                    let source_names = group_sources.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ");
                    scan_guard.record_step(
                        "start_scan",
                        Some(format!("正在探测会话源: {source_names}")),
                        None,
                        None,
                    );
                }

                let mut group_results = Vec::new();
                let mut group_errors = Vec::new();

                for source in group_sources {
                    ensure_conversation_sync_not_cancelled(cancellation)?;
                    let completed = completed_source_count.load(std::sync::atomic::Ordering::Relaxed);
                    let current_completed = {
                        let lock = completed_adapter_ids.lock().await;
                        lock.clone()
                    };
                    {
                        let mut lock = on_progress_mutex.lock().await;
                        (**lock)(completed, total_source_count, Some(source.name.clone()), &current_completed);
                    }

                    let worker_id = format!("{}:{}", adapter_id, source.id);
                    let progress_task_runtime = task_runtime.clone();
                    let task_id_string = task_id.map(|s| s.to_string());
                    let scan_stage_id_clone = scan_stage_id.clone();
                    let sync_stage_id_clone = sync_stage_id.clone();
                    let default_worker = worker_id.clone();

                    let progress_listener: crate::backend::infrastructure::conversations::ExternalAdapterProgressListener =
                        std::sync::Arc::new(move |progress| {
                            if let Some(ref tid) = task_id_string {
                                let is_scan = progress.stage.as_deref() == Some("scan");
                                let target_stage = if is_scan {
                                    &scan_stage_id_clone
                                } else {
                                    // 当出现 parse/sync 事件时，确保 scan_stage 已标记为 Succeeded，sync_stage 变为 Running
                                    let _ = progress_task_runtime.update_stage_status(tid, &scan_stage_id_clone, StageStatus::Succeeded);
                                    let _ = progress_task_runtime.update_stage_status(tid, &sync_stage_id_clone, StageStatus::Running);
                                    &sync_stage_id_clone
                                };

                                let worker_name = progress.worker.clone().unwrap_or_else(|| default_worker.clone());
                                let op = progress.operation.clone().unwrap_or_else(|| "processing".to_string());

                                // 1. 内存中持久维护活跃 worker，不随每次回调丢弃，杜绝闪烁
                                let activity = TaskActivity {
                                    stage_id: target_stage.clone(),
                                    worker_id: worker_name,
                                    operation: op.clone(),
                                    path: None,
                                    display_path: progress.path.clone(),
                                    started_at: chrono::Utc::now().to_rfc3339(),
                                    current: progress.current,
                                    total: progress.total,
                                };
                                let _ = progress_task_runtime.record_activity_silent(tid, activity);

                                // 2. 沉淀为常驻历史步骤
                                let _ = progress_task_runtime.record_stage_step(
                                    tid,
                                    target_stage,
                                    op,
                                    progress.path.clone(),
                                    progress.current,
                                    progress.total,
                                );

                                // 3. 阶段数值与 note 更新
                                let note = match (&progress.path, &progress.operation) {
                                    (Some(p), Some(o)) => Some(format!("{o}: {p}")),
                                    (Some(p), None) => Some(p.clone()),
                                    (None, Some(o)) => Some(o.clone()),
                                    (None, None) => None,
                                };
                                if let (Some(curr), total_opt) = (progress.current, progress.total) {
                                    let _ = progress_task_runtime.set_stage_progress(
                                        tid,
                                        target_stage,
                                        curr,
                                        total_opt,
                                        note,
                                    );
                                } else if let Some(note_str) = note {
                                    let _ = progress_task_runtime.set_stage_progress(
                                        tid,
                                        target_stage,
                                        0,
                                        None,
                                        Some(note_str),
                                    );
                                }
                            }
                        });

                    let on_progress_mutex_detail = on_progress_mutex.clone();
                    let completed_detail = completed_source_count.clone();
                    let completed_adapter_ids_detail = completed_adapter_ids.clone();
                    let progress_task_runtime_detail = task_runtime.clone();
                    let task_id_detail = task_id.map(|s| s.to_string());
                    let sync_stage_id_detail = sync_stage_id.clone();
                    let scan_stage_id_detail = scan_stage_id.clone();
                    let worker_id_detail = worker_id.clone();
                    let mut on_detail = move |msg: String| {
                        let completed = completed_detail.load(std::sync::atomic::Ordering::Relaxed);
                        let current_completed = {
                            let lock = completed_adapter_ids_detail.try_lock();
                            lock.map(|g| g.clone()).unwrap_or_default()
                        };
                        if let Ok(mut lock) = on_progress_mutex_detail.try_lock() {
                            (**lock)(completed, total_source_count, Some(msg.clone()), &current_completed);
                        }
                        if let Some(ref tid) = task_id_detail {
                            if msg.contains(
                                crate::backend::application::conversations::conversation_sync_support::CONVERSATION_SYNC_PERSISTING_PHASE,
                            ) {
                                let _ = progress_task_runtime_detail.remove_activity(tid, &sync_stage_id_detail, &worker_id_detail);
                                let _ = progress_task_runtime_detail.remove_activity(tid, &scan_stage_id_detail, &worker_id_detail);
                                let _ = progress_task_runtime_detail.set_stage_progress(
                                    tid,
                                    &sync_stage_id_detail,
                                    0,
                                    None,
                                    Some(msg),
                                );
                            }
                        }
                    };

                    let sync_result = self
                        .sync_single_conversation_source(
                            &source,
                            params,
                            record_kind,
                            settings,
                            cancellation,
                            Some(progress_listener),
                            &mut on_detail,
                        )
                        .await;

                    // source 完成后平滑清理 worker activity
                    if let Some(tid) = task_id {
                        let _ = task_runtime.remove_activity(tid, &sync_stage_id, &worker_id);
                        let _ = task_runtime.remove_activity(tid, &scan_stage_id, &worker_id);
                    }

                    let completed =
                        completed_source_count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                    let current_completed = {
                        let lock = completed_adapter_ids.lock().await;
                        lock.clone()
                    };
                    {
                        let mut lock = on_progress_mutex.lock().await;
                        (**lock)(completed, total_source_count, None, &current_completed);
                    }

                    match sync_result {
                        Ok(Some(result)) => {
                            group_results.push(result);
                        }
                        Ok(None) => {}
                        Err(error) => {
                            if let Some(tid) = task_id {
                                let _ = task_runtime.update_stage_status(tid, &sync_stage_id, StageStatus::Failed);
                            }
                            if params.source_id.is_some() {
                                return Err(error);
                            }
                            group_errors.push(serde_json::json!({
                                "source_id": source.id,
                                "adapter_id": source.adapter_id,
                                "message": error.to_string()
                            }));
                        }
                    }
                }

                let mut task_failures = Vec::new();
                for err in &group_errors {
                    let msg = err.get("message").and_then(Value::as_str).unwrap_or("未知数据源错误");
                    let src_id = err.get("source_id").and_then(Value::as_str);
                    task_failures.push(TaskFailure {
                        code: "SOURCE_SYNC_FAILED".to_string(),
                        message: msg.to_string(),
                        stage: sync_stage_id.clone(),
                        identity: src_id.map(ToString::to_string),
                        retryable: true,
                        path: None,
                        timestamp: chrono::Utc::now().to_rfc3339(),
                    });
                }
                let mut session_failure_count = 0;
                for result in &group_results {
                    if let Some(failures) = result.get("session_failures").and_then(Value::as_array) {
                        for fail in failures {
                            session_failure_count += 1;
                            let ext_id = fail
                                .get("session_external_id")
                                .or_else(|| fail.get("external_id"))
                                .and_then(Value::as_str);
                            let msg = fail
                                .get("error_message")
                                .or_else(|| fail.get("error"))
                                .and_then(Value::as_str)
                                .unwrap_or("会话导入失败");
                            let code = fail
                                .get("error_code")
                                .and_then(Value::as_str)
                                .unwrap_or("SESSION_IMPORT_FAILED");
                            let retryable = fail
                                .get("retryable")
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            task_failures.push(TaskFailure {
                                code: code.to_string(),
                                message: msg.to_string(),
                                stage: sync_stage_id.clone(),
                                identity: ext_id.map(ToString::to_string),
                                retryable,
                                path: None,
                                timestamp: chrono::Utc::now().to_rfc3339(),
                            });
                        }
                    }
                }

                let total_failures = group_errors.len() + session_failure_count;
                let has_success = !group_results.is_empty();
                let sync_status = if total_failures == 0 {
                    StageStatus::Succeeded
                } else if has_success {
                    StageStatus::PartialSuccess
                } else {
                    StageStatus::Failed
                };

                // 所有 source 处理完成后，按真实结果推进各阶段状态与错误记录
                if let Some(tid) = task_id {
                    let _ = task_runtime.update_stage_status(tid, &scan_stage_id, StageStatus::Succeeded);
                    let _ = task_runtime.finish_stage(
                        tid,
                        &sync_stage_id,
                        sync_status,
                        Vec::new(),
                        task_failures,
                        Vec::new(),
                    );

                    if has_success {
                        let _ = task_runtime.update_stage_status(tid, &persist_stage_id, StageStatus::Running);
                        let _ = task_runtime.record_stage_step(
                            tid,
                            &persist_stage_id,
                            "persist_completed",
                            Some(format!("共成功处理 {} 个数据源会话，{} 个失败", group_results.len(), total_failures)),
                            Some(group_results.len() as u64),
                            Some(group_results.len() as u64),
                        );
                        let _ = task_runtime.set_stage_progress(
                            tid,
                            &persist_stage_id,
                            1,
                            Some(1),
                            Some("会话事实已安全入库；搜索索引由后台异步追平".to_string()),
                        );
                        let persist_status = if total_failures == 0 {
                            StageStatus::Succeeded
                        } else {
                            StageStatus::PartialSuccess
                        };
                        let _ = task_runtime.finish_stage(
                            tid,
                            &persist_stage_id,
                            persist_status,
                            Vec::new(),
                            Vec::new(),
                            Vec::new(),
                        );
                    } else {
                        let _ = task_runtime.finish_stage(
                            tid,
                            &persist_stage_id,
                            StageStatus::Skipped,
                            Vec::new(),
                            Vec::new(),
                            Vec::new(),
                        );
                    }
                }

                // 该应用（adapter）已完成落库，加入 completed_adapter_ids 并立即通知外部触发前端增量刷新！
                let current_completed = {
                    let mut lock = completed_adapter_ids.lock().await;
                    if !lock.contains(&adapter_id) {
                        lock.push(adapter_id.clone());
                    }
                    lock.clone()
                };
                let completed = completed_source_count.load(std::sync::atomic::Ordering::Relaxed);
                {
                    let mut lock = on_progress_mutex.lock().await;
                    (**lock)(completed, total_source_count, None, &current_completed);
                }

                Ok((group_results, group_errors))
            });
        }

        let group_outcomes = futures::future::join_all(group_futures).await;
        let mut results = Vec::new();
        let mut errors = Vec::new();

        for outcome in group_outcomes {
            match outcome {
                Ok((group_results, group_errors)) => {
                    results.extend(group_results);
                    errors.extend(group_errors);
                }
                Err(error) => {
                    return Err(error);
                }
            }
        }

        if !params.dry_run && !results.is_empty() {
            self.runtime.notify_domain_events();
        }

        if results.is_empty()
            && errors.is_empty()
            && skipped.is_empty()
            && has_explicit_target(&params)
        {
            // An explicitly requested source/adapter that matches nothing is a
            // real, actionable miss — never swallowed by the #349 empty-run
            // outcome. Name the target so the user can fix it.
            return Err(AppError::NotFound(format!(
                "no matching conversation sources for {}; install or enable the plugin first",
                describe_explicit_target(&params)
            )));
        }

        let total_session_failures = results
            .iter()
            .filter_map(|r| r.get("session_failures").and_then(Value::as_array))
            .map(|arr| arr.len())
            .sum::<usize>();

        if let Some(task_id) = task_id {
            // #349: empty runs report the reason instead of a misleading
            // "成功同步 0 个数据源"; real runs keep the success/partial/failure text.
            apply_sync_task_outcome(
                task_runtime,
                task_id,
                &diagnostics,
                results.len(),
                errors.len(),
                total_session_failures,
            );
        }

        let mut legacy_reprojection = crate::backend::store::LegacyReprojectionReport::default();
        if !params.dry_run
            && !empty_run
            && matches!(params.mode, ConversationSyncMode::Full)
            && !matches!(
                record_kind,
                Some(crate::backend::domain::conversations::ConversationRecordKind::Web)
            )
            && !cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
        {
            let mut visited_ids = std::collections::BTreeSet::new();
            for item in &results {
                let Some(source_id) = item.get("source_id").and_then(Value::as_str) else {
                    continue;
                };
                if let Some(ext_ids) = item.get("succeeded_external_ids").and_then(Value::as_array)
                {
                    for ext in ext_ids.iter().filter_map(Value::as_str) {
                        visited_ids.insert(crate::backend::domain::stable_id(
                            "conversation-session",
                            &[source_id, ext],
                        ));
                    }
                }
            }
            match self
                .reproject_legacy_stored_sessions(
                    params.source_id.as_deref(),
                    params.adapter_id.as_deref(),
                    &visited_ids,
                    cancellation,
                )
                .await
            {
                Ok(report) => {
                    if report.updated_sessions > 0 {
                        self.runtime.notify_domain_events();
                    }
                    legacy_reprojection = report;
                }
                Err(error) => {
                    tracing::warn!(
                        action = "conversation.legacy_reproject",
                        error = %error,
                        "legacy stored session reprojection failed after full sync"
                    );
                }
            }
        }

        if !params.dry_run
            && !empty_run
            && params.source_id.is_none()
            && params.adapter_id.is_none()
            && record_kind.is_none()
            && errors.is_empty()
        {
            crate::backend::store::mark_conversation_payload_policy_applied_sqlx(
                self.db.pool(),
                self.tenant_id(),
                crate::backend::infrastructure::conversations::CONVERSATION_PAYLOAD_POLICY_VERSION,
            )
            .await
            .map_err(conversation_storage_error)?;
        }
        let legacy_cards_upgraded = results
            .iter()
            .filter_map(|result| result.get("legacy_cards_upgraded").and_then(Value::as_u64))
            .sum::<u64>();
        // 本次同步新落库轮次里出现的模型按需查价：这是尽力而为的副作用，
        // 拉价失败只记 warn，绝不让同步整体失败，也不阻塞主同步流程。
        let newly_priced_models = if params.dry_run || empty_run || options.skip_price_lookup {
            0
        } else {
            let task_ctx = task_id.and_then(|tid| task_runtime.task_context(tid).ok());
            let guard = task_ctx
                .as_ref()
                .map(|ctx| ctx.enter_stage(stages::PRICE_USAGE_MODELS));
            if let Some(ref guard) = guard {
                guard.record_step(
                    "price_models",
                    Some("正在补齐新模型参考价".to_string()),
                    None,
                    None,
                );
            }
            match tokio::time::timeout(
                std::time::Duration::from_secs(8),
                self.price_newly_synced_usage_models(&results, record_kind),
            )
            .await
            {
                Ok(count) => count,
                Err(_) => {
                    tracing::warn!(
                        action = "conversation.pricing_lookup",
                        "on-demand pricing exceeded 8s after conversation sync; continuing"
                    );
                    0
                }
            }
        };
        tracing::info!(
            action = "conversation.sync",
            legacy_cards_upgraded = %legacy_cards_upgraded,
            reprojected_legacy_sessions = %legacy_reprojection.updated_sessions,
            newly_priced_models = %newly_priced_models,
            source_count = %results.len(),
            error_count = %errors.len(),
            dry_run = %params.dry_run,
            mode = %format!("{:?}", params.mode).to_ascii_lowercase(),
            "Conversation sync completed"
        );
        Ok(json!({
            "dry_run": params.dry_run,
            "mode": params.mode,
            "outcome": diagnostics.outcome.as_str(),
            "skippedPlugins": diagnostics.skipped_plugins_value(),
            "record_kind": record_kind.map(|kind| match kind {
                crate::backend::domain::conversations::ConversationRecordKind::Session => "session",
                crate::backend::domain::conversations::ConversationRecordKind::Web => "web",
            }),
            "results": results,
            "errors": errors,
            "skipped": skipped,
            "legacy_cards_upgraded": legacy_cards_upgraded,
            "reprojected_legacy_sessions": legacy_reprojection.updated_sessions,
            "scanned_legacy_sessions": legacy_reprojection.scanned_sessions,
            "newly_priced_models": newly_priced_models
        }))
    }

    /// 本次同步实际落库的会话里出现过哪些 `(provider, model)`，落入台账并按需补齐定价。
    ///
    /// - 台账收录覆盖所有带非空 `model` 的本地轮次（无论是否有 `usage_json`）与网页记录；
    /// - 按需查价仅对非网页记录且实际带 `usage_json` 的模型发起，避免无谓查价与假费用。
    pub(crate) async fn price_newly_synced_usage_models(
        &self,
        results: &[Value],
        record_kind: Option<crate::backend::domain::conversations::ConversationRecordKind>,
    ) -> usize {
        use crate::backend::domain::conversations::ConversationRecordKind;

        let mut observed: Vec<(String, String)> = Vec::new();
        let mut session_ids: Vec<String> = Vec::new();

        if record_kind != Some(ConversationRecordKind::Web) {
            session_ids = collect_synced_session_ids_with_prefix(results, "conversation-session");
            observed.extend(
                self.collect_observed_models_for_kind(
                    &session_ids,
                    ConversationRecordKind::Session,
                )
                .await,
            );
        }

        if record_kind != Some(ConversationRecordKind::Session) {
            let web_session_ids =
                collect_synced_session_ids_with_prefix(results, "web-record-session");
            observed.extend(
                self.collect_observed_models_for_kind(
                    &web_session_ids,
                    ConversationRecordKind::Web,
                )
                .await,
            );
        }

        if !observed.is_empty() {
            // 先把本次观测到的原始模型全部落进台账（只插不改，人工 rebind / ignore 不受影响）。
            // 脏文本原始模型同样入账，只是 target 为 NULL —— 「本机确实见过这个名字」必须
            // 在台账里可见，不能因为无法自动归并就消失。台账失败只告警，不影响同步主流程。
            let binding_inputs: Vec<AutoBindingInput> = observed
                .iter()
                .map(|(provider, model)| AutoBindingInput {
                    raw_model: model.clone(),
                    provider: provider.clone(),
                    target_base_model_id: canonical_base_model(model),
                })
                .collect();
            if let Err(error) = upsert_auto_bindings_sqlx(
                self.db.pool(),
                self.tenant_id(),
                &binding_inputs,
                AutoBindingWriteMode::InsertMissingOnly,
            )
            .await
            {
                tracing::warn!(
                    action = "conversation.pricing_lookup",
                    error = %error,
                    "failed to record auto bindings after conversation sync; continuing"
                );
            }
        }

        if record_kind == Some(ConversationRecordKind::Web) || session_ids.is_empty() {
            return 0;
        }

        let usage_observed =
            match crate::backend::store::load_usage_provider_models_for_sessions_sqlx(
                self.db.pool(),
                self.tenant_id(),
                &session_ids,
            )
            .await
            {
                Ok(rows) => rows,
                Err(error) => {
                    tracing::warn!(
                        action = "conversation.pricing_lookup",
                        error = %error,
                        "failed to collect synced usage models"
                    );
                    return 0;
                }
            };
        if usage_observed.is_empty() {
            return 0;
        }

        // 查价直接吃原始 `(provider, raw_model)`：台账解析（rebind 目标优先、ignore 跳过、
        // 其余走规范底座）统一由 `ensure_models_priced` 负责。若在这里先规范化，人工改绑
        // 与忽略规则会因为查不到原始名而全部失效。
        match self.ensure_models_priced(&usage_observed).await {
            Ok(count) => count,
            Err(error) => {
                tracing::warn!(
                    action = "conversation.pricing_lookup",
                    error = %error,
                    "on-demand pricing failed after conversation sync"
                );
                0
            }
        }
    }

    async fn collect_observed_models_for_kind(
        &self,
        session_ids: &[String],
        record_kind: crate::backend::domain::conversations::ConversationRecordKind,
    ) -> Vec<(String, String)> {
        if session_ids.is_empty() {
            return Vec::new();
        }
        match crate::backend::store::load_observed_provider_models_for_sessions_sqlx(
            self.db.pool(),
            self.tenant_id(),
            session_ids,
            record_kind,
        )
        .await
        {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(
                    action = "conversation.pricing_lookup",
                    ?record_kind,
                    error = %error,
                    "failed to collect synced observed models"
                );
                Vec::new()
            }
        }
    }

    pub(crate) async fn reproject_legacy_stored_sessions(
        &self,
        source_id: Option<&str>,
        adapter_id: Option<&str>,
        exclude_session_ids: &std::collections::BTreeSet<String>,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<crate::backend::store::LegacyReprojectionReport> {
        ensure_conversation_sync_not_cancelled(cancellation)?;
        let origins = crate::backend::store::load_sessions_for_reprojection_sqlx(
            self.db.pool(),
            self.tenant_id(),
            source_id,
            adapter_id,
            exclude_session_ids,
        )
        .await
        .map_err(conversation_storage_error)?;
        if origins.is_empty() {
            return Ok(crate::backend::store::LegacyReprojectionReport::default());
        }

        let runner_path =
            crate::backend::infrastructure::conversations::ensure_reproject_runner_scripts()
                .map_err(|error| AppError::External(error.to_string()))?;
        let settings = self.app_settings_value();
        let node_program =
            crate::backend::infrastructure::conversations::runtime_requirements::configured_runtime_program(
                &crate::backend::infrastructure::conversations::ConversationAdapterRuntimeKind::Node,
                &settings,
            );

        #[derive(serde::Serialize)]
        struct BatchInput<'a> {
            sessions: Vec<&'a crate::backend::store::ReprojectStoredSessionPayload>,
        }
        #[derive(serde::Deserialize)]
        struct BatchOutput {
            sessions: Vec<crate::backend::store::ReprojectStoredSessionPayload>,
        }

        let mut total_report = crate::backend::store::LegacyReprojectionReport::default();
        const REPROJECT_BATCH_SIZE: usize = 64;

        for chunk in origins.chunks(REPROJECT_BATCH_SIZE) {
            ensure_conversation_sync_not_cancelled(cancellation)?;
            let batch_input = BatchInput {
                sessions: chunk.iter().map(|o| &o.payload).collect(),
            };
            let input_bytes = serde_json::to_vec(&batch_input)
                .map_err(|err| AppError::External(err.to_string()))?;
            let output_bytes = crate::backend::infrastructure::conversations::run_reproject_runner(
                &runner_path,
                &node_program,
                &input_bytes,
            )
            .await
            .map_err(|err| AppError::External(err.to_string()))?;
            let parsed: BatchOutput = serde_json::from_slice(&output_bytes).map_err(|err| {
                AppError::External(format!("invalid reproject runner output: {err}"))
            })?;
            let report = crate::backend::store::apply_reprojected_sessions_sqlx(
                self.db.pool(),
                self.tenant_id(),
                chunk,
                &parsed.sessions,
            )
            .await
            .map_err(conversation_storage_error)?;
            total_report.scanned_sessions += report.scanned_sessions;
            total_report.updated_sessions += report.updated_sessions;
            total_report.skipped_unchanged_sessions += report.skipped_unchanged_sessions;
            total_report.failed_sessions += report.failed_sessions;
        }

        Ok(total_report)
    }
}

#[cfg(test)]
#[path = "conversation_sync_pipeline_tests.rs"]
mod tests;
