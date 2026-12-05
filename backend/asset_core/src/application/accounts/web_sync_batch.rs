use super::dto::{WebAccountSyncItemResult, WebAccountSyncItemStatus, WebAccountsSyncResult};
use super::params::{AccountListParams, WebAccountsSyncParams};
use super::web_sync_orchestrator::{
    load_source_sync_cursor, SilentSyncParams, SilentSyncStepResult, WebSyncTrigger,
};
use super::web_takeover::{
    locked_engine_from_config, run_interactive_plugin_session, InteractiveSessionOutcome,
    InteractiveSessionParams,
};
use crate::backend::application::{AppError, AppResult, AppService, ConversationSyncMode};
use crate::backend::domain::{
    Account, AccountCredentialSnapshot, AccountDomain, AccountStatus, ConversationStream,
    WebSyncAccountConfig,
};
use crate::backend::infrastructure::conversations::web_plugin_v2::{
    sanitize_plugin_error_message, WebPluginAction, WebPluginManifest, WebPluginMode,
    WebPluginNeedInteractiveEvent,
};
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, StageStatus, TaskContext, TaskHandle, TaskKind,
    TaskOutput, TaskSpec,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// 批量同步 phase 1（L1 HTTP → L2 Headless）的分组并发门。
///
/// 口径沿用任务中心「分组并发」约定（Issue #33 / ADR-0017：最多 4 组并发、组内串行），
/// 这里每个待同步账号即一组，故并发上限固定为 4，不随账号数量放大。
const BATCH_SYNC_CONCURRENCY: usize = 4;

struct BatchAccountTarget {
    account: Account,
    web_sync: WebSyncAccountConfig,
    source: ConversationStream,
    manifest: WebPluginManifest,
    work_dir: PathBuf,
    cursor: Option<Value>,
}

struct PendingTakeoverItem {
    target: BatchAccountTarget,
    need: WebPluginNeedInteractiveEvent,
    credentials: Option<AccountCredentialSnapshot>,
}

enum PhaseOneOutcome {
    Succeeded(WebAccountSyncItemResult),
    NeedInteractive(Box<PendingTakeoverItem>),
    Failed(WebAccountSyncItemResult),
}

impl AppService {
    pub fn start_web_accounts_sync_task(
        &self,
        params: WebAccountsSyncParams,
    ) -> AppResult<TaskHandle<WebAccountsSyncResult>> {
        let dedup_key = if params.account_ids.len() == 1 {
            Some(format!("web-sync:{}", params.account_ids[0]))
        } else if let Some(site_id) = params.site_id.as_deref() {
            Some(format!("web-sync-site:{site_id}"))
        } else {
            Some("web-sync:all".to_string())
        };
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::AUTH_VERIFY, "校验与静默同步账号")
            .stage(stages::HARVEST, "抓取网页会话记录")
            .stage(stages::WAITING_INTERACTIVE, "等待交互式验证接管")
            .stage(stages::IMPORT, "写入网页会话与凭据")
            .stage(stages::FINALIZE, "完成批量同步")
            .build();
        let spec = TaskSpec::global(TaskKind::WebAccountSync, dedup_key)
            .with_tenant_id(self.tenant_id())
            .with_title("同步网页账号")
            .with_conflict_policy(ConflictPolicy::Reject)
            .with_pipeline(pipeline);
        let service = self.clone();
        self.spawn_pipeline_task(spec, move |ctx| async move {
            let allow_interactive = params.allow_interactive.unwrap_or(true);
            let trigger = if allow_interactive {
                WebSyncTrigger::ManualInteractive
            } else {
                WebSyncTrigger::BackgroundSilent
            };
            let result = service
                .sync_web_accounts_with_context(params, trigger, Some(&ctx))
                .await
                .map_err(|err| {
                    crate::backend::infrastructure::error::InfraError::external(
                        sanitize_plugin_error_message(&err.to_string()),
                    )
                })?;
            Ok(TaskOutput::with_summary(result, "网页账号同步完成"))
        })
    }

    pub async fn sync_web_accounts_with_context(
        &self,
        params: WebAccountsSyncParams,
        trigger: WebSyncTrigger,
        task_ctx: Option<&TaskContext>,
    ) -> AppResult<WebAccountsSyncResult> {
        let allow_interactive = match trigger {
            WebSyncTrigger::BackgroundSilent => false,
            WebSyncTrigger::ManualInteractive => params.allow_interactive.unwrap_or(true),
        };
        let targets = self.collect_batch_targets(&params).await?;

        let mut items = Vec::with_capacity(targets.len());
        let mut pending_takeovers = Vec::new();
        let mut takeover_queue_order = Vec::new();

        // Phase 1: 并行执行所有账号的静默阶段（L1 HTTP -> L2 Headless），
        // 遇到 need_interactive 的账号在释放无头锁后进入串行队列，不阻塞其它账号。
        let auth_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::AUTH_VERIFY));
        let harvest_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::HARVEST));
        let semaphore = Arc::new(Semaphore::new(BATCH_SYNC_CONCURRENCY));
        let mut futures = Vec::with_capacity(targets.len());
        for (index, target) in targets.into_iter().enumerate() {
            let sem = Arc::clone(&semaphore);
            let service = self.clone();
            let mode = params.mode;
            futures.push(async move {
                let _permit = sem
                    .acquire()
                    .await
                    .map_err(|_| AppError::Cancelled("web sync semaphore closed".to_string()))?;
                let outcome = service.run_phase_one_account(target, mode, task_ctx).await;
                Ok::<(usize, PhaseOneOutcome), AppError>((index, outcome))
            });
        }

        let mut indexed_results = futures::future::try_join_all(futures).await?;
        indexed_results.sort_by_key(|(index, _)| *index);
        for (_, outcome) in indexed_results {
            match outcome {
                PhaseOneOutcome::Succeeded(item) | PhaseOneOutcome::Failed(item) => {
                    items.push(item);
                }
                PhaseOneOutcome::NeedInteractive(pending) => {
                    pending_takeovers.push(*pending);
                }
            }
        }
        drop(harvest_guard);
        drop(auth_guard);

        // Phase 2: 串行弹窗接管待验证账号（后台静默模式绝不弹窗，直接标为 needs_reauth）。
        let mut wait_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::WAITING_INTERACTIVE));
        if let Some(guard) = wait_guard.as_mut() {
            if pending_takeovers.is_empty() || !allow_interactive {
                guard.finish_with_status(StageStatus::Skipped);
            }
        }
        for pending in pending_takeovers {
            if task_ctx.is_some_and(TaskContext::is_cancelled) {
                break;
            }
            if !allow_interactive
                || !pending
                    .target
                    .manifest
                    .supports_mode(WebPluginMode::Interactive)
            {
                let code = pending.need.reason.account_error_code();
                let _ = self
                    .mark_account_needs_reauth(
                        &pending.target.account.id,
                        code,
                        pending.need.message.as_deref(),
                    )
                    .await;
                items.push(make_error_item(
                    pending.target.account.id,
                    pending.target.web_sync.site_id,
                    WebAccountSyncItemStatus::NeedsReauth,
                    false,
                    code,
                    pending.need.message,
                ));
                continue;
            }

            let target_url = pending
                .need
                .target_url
                .clone()
                .or_else(|| pending.target.manifest.site_url.clone())
                .unwrap_or_default();
            if let Some(guard) = wait_guard.as_ref() {
                let meta = json!({
                    "account_id": pending.target.account.id,
                    "site_id": pending.target.web_sync.site_id,
                    "reason": pending.need.reason,
                    "target_url": target_url,
                    "message": pending.need.message,
                });
                guard.set_metadata(Some(meta));
                guard.record_step(
                    "waiting_interactive",
                    Some(format!(
                        "等待账号 {} 交互接管 ({})",
                        pending.target.account.display_name, pending.target.web_sync.site_id
                    )),
                    None,
                    None,
                );
            }
            takeover_queue_order.push(pending.target.account.id.clone());
            let item = self
                .run_phase_two_takeover(pending, &target_url, params.mode, task_ctx)
                .await;
            if let Some(guard) = wait_guard.as_ref() {
                guard.set_metadata(None);
            }
            items.push(item);
        }
        drop(wait_guard);

        // 收尾两阶段是「成对发事件」的登记仪式，不承载异步载荷：
        // 每账号的写入发生在 phase 1 的 `persist_v2_sync_sessions_and_state`
        // 与 phase 2 的接管续跑里（见 `run_phase_one_account` / `run_phase_two_takeover`），
        // 这里 enter 后立即 drop 只为把 import / finalize 从 pending 收口为 succeeded，
        // 与 `web_login.rs` / `web_import.rs` 的 FINALIZE 收尾标记保持同一 ADR-0017 口径。
        let _import_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::IMPORT));
        let _finalize_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::FINALIZE));
        Ok(summarize_batch_result(items, takeover_queue_order))
    }

    async fn collect_batch_targets(
        &self,
        params: &WebAccountsSyncParams,
    ) -> AppResult<Vec<BatchAccountTarget>> {
        let views = self
            .list_accounts(AccountListParams {
                domain: Some(AccountDomain::Web),
                site_id: params.site_id.clone(),
                ..Default::default()
            })
            .await?;
        // #346: the sync gate is "plugin declared enabled in plugins.json AND
        // account status Active". The declaration is read once for the batch.
        let enablement = self.load_plugin_enablement().await?;
        let mut targets = Vec::new();
        for view in views {
            if view.account.status == AccountStatus::Disabled {
                continue;
            }
            if !params.account_ids.is_empty()
                && !params.account_ids.iter().any(|id| id == &view.account.id)
            {
                continue;
            }
            let Some(web_sync) = view.web_sync else {
                continue;
            };
            if !enablement.is_adapter_enabled(&web_sync.site_id) {
                tracing::info!(
                    action = "web_account.sync.skipped",
                    site_id = %web_sync.site_id,
                    account_id = %view.account.id,
                    reason = "plugin_disabled",
                    "web account batch sync skipped because the plugin is not enabled in plugins.json"
                );
                continue;
            }
            let Some(source) =
                crate::backend::application::conversations::conversation_streams::load_source(
                    self.db.pool(),
                    self.tenant_id(),
                    &web_sync.source_id,
                )
                .await?
            else {
                continue;
            };
            let work_dir = self
                .resolve_source_work_dir(&web_sync)
                .await
                .unwrap_or_else(|| self.web_account_work_dir(&web_sync.site_id, &view.account.id));
            let Some(manifest) = self
                .resolve_web_plugin_for_site(&web_sync.site_id, Some(&work_dir))
                .await?
            else {
                continue;
            };
            let cursor = if matches!(params.mode, ConversationSyncMode::Full) {
                None
            } else {
                load_source_sync_cursor(&source)
            };
            targets.push(BatchAccountTarget {
                account: view.account,
                web_sync,
                source,
                manifest,
                work_dir,
                cursor,
            });
        }
        Ok(targets)
    }

    async fn run_phase_one_account(
        &self,
        target: BatchAccountTarget,
        mode: ConversationSyncMode,
        task_ctx: Option<&TaskContext>,
    ) -> PhaseOneOutcome {
        match self
            .run_silent_sync_levels(SilentSyncParams {
                account: &target.account,
                web_sync: &target.web_sync,
                manifest: &target.manifest,
                work_dir: &target.work_dir,
                cursor: target.cursor.as_ref(),
                persist_realtime: true,
                task_ctx,
                stage_id: Some(stages::HARVEST),
                cancellation: None,
            })
            .await
        {
            Ok(SilentSyncStepResult::Succeeded { output }) => {
                match self
                    .persist_v2_sync_sessions_and_state(
                        &target.account.id,
                        &target.source,
                        mode,
                        false,
                        &output,
                    )
                    .await
                {
                    Ok((import_result, _)) => PhaseOneOutcome::Succeeded(make_success_item(
                        target.account.id,
                        target.web_sync.site_id,
                        false,
                        import_result,
                    )),
                    Err(err) => PhaseOneOutcome::Failed(make_error_item(
                        target.account.id,
                        target.web_sync.site_id,
                        WebAccountSyncItemStatus::Failed,
                        false,
                        "import_failed",
                        Some(err.to_string()),
                    )),
                }
            }
            Ok(SilentSyncStepResult::NeedInteractive { need, credentials }) => {
                PhaseOneOutcome::NeedInteractive(Box::new(PendingTakeoverItem {
                    target,
                    need,
                    credentials,
                }))
            }
            Err(err) => PhaseOneOutcome::Failed(make_error_item(
                target.account.id,
                target.web_sync.site_id,
                WebAccountSyncItemStatus::Failed,
                false,
                "sync_failed",
                Some(err.to_string()),
            )),
        }
    }

    async fn run_phase_two_takeover(
        &self,
        pending: PendingTakeoverItem,
        target_url: &str,
        mode: ConversationSyncMode,
        task_ctx: Option<&TaskContext>,
    ) -> WebAccountSyncItemResult {
        let account_id = pending.target.account.id.clone();
        let site_id = pending.target.web_sync.site_id.clone();
        if target_url.trim().is_empty() {
            return make_error_item(
                account_id,
                site_id,
                WebAccountSyncItemStatus::Failed,
                true,
                "missing_target_url",
                Some("interactive target_url is required".to_string()),
            );
        }
        let locked = locked_engine_from_config(&pending.target.web_sync);
        let settings = self.app_settings_value();
        let outcome = run_interactive_plugin_session(InteractiveSessionParams {
            service: self,
            manifest: &pending.target.manifest,
            action: WebPluginAction::Sync,
            auth_type: pending.target.account.auth_type,
            account_id: &pending.target.account.id,
            site_id: &pending.target.web_sync.site_id,
            target_url,
            locked_engine: locked.as_ref(),
            credentials: pending.credentials.as_ref(),
            cursor: pending.target.cursor.as_ref(),
            work_dir: &pending.target.work_dir,
            settings: &settings,
            persist_realtime: true,
            task_ctx,
            stage_id: Some(stages::WAITING_INTERACTIVE),
            cancellation: None,
        })
        .await;

        match outcome {
            Ok(InteractiveSessionOutcome::Completed { output, .. }) if output.is_ok() => match self
                .persist_v2_sync_sessions_and_state(
                    &pending.target.account.id,
                    &pending.target.source,
                    mode,
                    false,
                    &output,
                )
                .await
            {
                Ok((import_result, _)) => {
                    make_success_item(account_id, site_id, true, import_result)
                }
                Err(err) => make_error_item(
                    account_id,
                    site_id,
                    WebAccountSyncItemStatus::Failed,
                    true,
                    "import_failed",
                    Some(err.to_string()),
                ),
            },
            Ok(InteractiveSessionOutcome::Completed { output, .. }) => {
                let msg = output
                    .result
                    .as_ref()
                    .and_then(|r| r.error_message.as_deref())
                    .unwrap_or("interactive sync failed")
                    .to_string();
                let _ = self
                    .mark_account_needs_reauth(&account_id, "sync_failed", Some(&msg))
                    .await;
                make_error_item(
                    account_id,
                    site_id,
                    WebAccountSyncItemStatus::Failed,
                    true,
                    "sync_failed",
                    Some(msg),
                )
            }
            Ok(InteractiveSessionOutcome::UserClosed) => {
                let msg = "user closed verification window";
                let _ = self
                    .mark_account_needs_reauth(&account_id, "user_cancelled", Some(msg))
                    .await;
                make_error_item(
                    account_id,
                    site_id,
                    WebAccountSyncItemStatus::SkippedUserClosed,
                    true,
                    "user_cancelled",
                    Some(msg.to_string()),
                )
            }
            Ok(InteractiveSessionOutcome::TimedOut) => {
                let msg = "interactive verification timed out";
                let _ = self
                    .mark_account_needs_reauth(&account_id, "interactive_timeout", Some(msg))
                    .await;
                make_error_item(
                    account_id,
                    site_id,
                    WebAccountSyncItemStatus::SkippedTimeout,
                    true,
                    "interactive_timeout",
                    Some(msg.to_string()),
                )
            }
            Ok(InteractiveSessionOutcome::Cancelled) => make_error_item(
                account_id,
                site_id,
                WebAccountSyncItemStatus::Failed,
                true,
                "cancelled",
                Some("task cancelled".to_string()),
            ),
            Err(err) => make_error_item(
                account_id,
                site_id,
                WebAccountSyncItemStatus::Failed,
                true,
                "interactive_error",
                Some(err.to_string()),
            ),
        }
    }
}

fn make_success_item(
    account_id: String,
    site_id: String,
    interactive_used: bool,
    import_result: crate::backend::store::ConversationImportResult,
) -> WebAccountSyncItemResult {
    WebAccountSyncItemResult {
        account_id,
        site_id,
        status: WebAccountSyncItemStatus::Succeeded,
        imported_sessions: import_result.session_count,
        changed_sessions: import_result.changed_session_count,
        skipped_sessions: import_result.skipped_session_count,
        interactive_used,
        error_code: None,
        error_message: None,
    }
}

fn make_error_item(
    account_id: String,
    site_id: String,
    status: WebAccountSyncItemStatus,
    interactive_used: bool,
    error_code: &str,
    error_message: Option<String>,
) -> WebAccountSyncItemResult {
    WebAccountSyncItemResult {
        account_id,
        site_id,
        status,
        imported_sessions: 0,
        changed_sessions: 0,
        skipped_sessions: 0,
        interactive_used,
        error_code: Some(error_code.to_string()),
        error_message: error_message
            .map(|msg| sanitize_plugin_error_message(&msg))
            .filter(|msg| !msg.is_empty()),
    }
}

fn summarize_batch_result(
    items: Vec<WebAccountSyncItemResult>,
    takeover_queue_order: Vec<String>,
) -> WebAccountsSyncResult {
    let mut result = WebAccountsSyncResult {
        takeover_queue_order,
        ..Default::default()
    };
    for item in &items {
        match item.status {
            WebAccountSyncItemStatus::Succeeded => result.succeeded_count += 1,
            WebAccountSyncItemStatus::NeedsReauth => result.needs_reauth_count += 1,
            WebAccountSyncItemStatus::SkippedUserClosed
            | WebAccountSyncItemStatus::SkippedTimeout => result.skipped_count += 1,
            WebAccountSyncItemStatus::Failed => result.failed_count += 1,
        }
    }
    result.items = items;
    result
}

#[cfg(test)]
#[path = "web_sync_batch_tests.rs"]
mod tests;
