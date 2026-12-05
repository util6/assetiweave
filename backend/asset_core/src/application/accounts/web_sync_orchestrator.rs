use super::web_takeover::{
    apply_credentials_updated, build_realtime_event_sink, locked_engine_from_config,
    persist_account_identity_if_present, persist_locked_browser_if_unset,
    run_interactive_plugin_session, InteractiveSessionOutcome, InteractiveSessionParams,
};
use crate::backend::application::conversations::conversation_adapters::conversation_storage_error;
use crate::backend::application::conversations::conversation_sync_support::conversation_sync_result_value;
use crate::backend::application::{AppError, AppResult, AppService, ConversationSyncMode};
use crate::backend::domain::{
    Account, AccountCredentialSnapshot, AccountStatus, ConversationStream,
    NormalizedConversationSession, WebSyncAccountConfig,
};
use crate::backend::infrastructure::browser_host::BrowserSession;
use crate::backend::infrastructure::conversations::web_plugin_v2::{
    resolve_web_plugin_v2_manifest, run_web_plugin_v2, sanitize_plugin_error_message,
    sanitize_plugin_error_text, WebPluginAction, WebPluginManifest, WebPluginMode,
    WebPluginNeedInteractiveEvent, WebPluginV2RunOptions, WebPluginV2RunOutput,
};
use crate::backend::infrastructure::conversations::ConversationSourceReadResult;
use crate::backend::infrastructure::error::InfraError;
use crate::backend::infrastructure::path_utils::expand_path;
use crate::backend::infrastructure::tasks::TaskContext;
use crate::backend::store::{
    begin_immediate, find_web_sync_config_by_source_sqlx, import_web_record_sessions_sqlx,
    load_conversation_stream_sqlx, load_web_sync_config_sqlx, update_account_sqlx_tx,
    update_web_sync_config_sqlx_tx, upsert_conversation_stream_sqlx_tx,
};
use chrono::Utc;
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSyncTrigger {
    ManualInteractive,
    BackgroundSilent,
}

pub(crate) struct SilentSyncParams<'a> {
    pub account: &'a Account,
    pub web_sync: &'a WebSyncAccountConfig,
    pub manifest: &'a WebPluginManifest,
    pub work_dir: &'a Path,
    pub cursor: Option<&'a Value>,
    pub persist_realtime: bool,
    pub task_ctx: Option<&'a TaskContext>,
    pub stage_id: Option<&'a str>,
    pub cancellation: Option<&'a CancellationToken>,
}

pub(crate) enum SilentSyncStepResult {
    Succeeded {
        output: WebPluginV2RunOutput,
    },
    NeedInteractive {
        need: WebPluginNeedInteractiveEvent,
        credentials: Option<AccountCredentialSnapshot>,
    },
}

impl AppService {
    pub(crate) fn common_runtime_dir_path(&self) -> PathBuf {
        self.runtime.config().common_runtime_dir()
    }

    pub(crate) async fn resolve_web_plugin_for_site(
        &self,
        site_id: &str,
        work_dir: Option<&Path>,
    ) -> AppResult<Option<WebPluginManifest>> {
        let adapter =
            crate::backend::application::conversations::conversation_storage::load_adapter(
                self.db.pool(),
                self.tenant_id(),
                site_id,
            )
            .await
            .map_err(conversation_storage_error)?;
        resolve_web_plugin_v2_manifest(adapter.as_ref(), work_dir).map_err(AppError::Infra)
    }

    pub(crate) fn web_account_work_dir(&self, site_id: &str, account_id: &str) -> PathBuf {
        self.runtime
            .config()
            .web_sources_root()
            .join(site_id)
            .join(account_id)
    }

    pub(crate) async fn run_silent_sync_levels(
        &self,
        params: SilentSyncParams<'_>,
    ) -> AppResult<SilentSyncStepResult> {
        let settings = self.app_settings_value();
        let common_dir = self.common_runtime_dir_path();
        let cancellation = params
            .cancellation
            .cloned()
            .or_else(|| params.task_ctx.map(TaskContext::cancellation));
        if cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled("web sync cancelled".to_string()));
        }
        let mut current_creds = self
            .account_credential_store()
            .read(&params.account.id)
            .map_err(AppError::Infra)?;

        if params.manifest.supports_mode(WebPluginMode::Http) && current_creds.is_some() {
            let sink = build_realtime_event_sink(
                self,
                &params.account.id,
                params.account.auth_type,
                current_creds.as_ref(),
                params.persist_realtime,
                params.task_ctx,
                params.stage_id,
            );
            let http_res = run_web_plugin_v2(WebPluginV2RunOptions {
                manifest: params.manifest,
                action: WebPluginAction::Sync,
                mode: WebPluginMode::Http,
                account_id: &params.account.id,
                site_id: &params.web_sync.site_id,
                target_url: None,
                cdp_endpoint: None,
                credentials: current_creds.as_ref(),
                cursor: params.cursor,
                work_dir: params.work_dir,
                common_runtime_dir: Some(&common_dir),
                settings: &settings,
                timeout: None,
                cancellation: cancellation.as_ref(),
                event_sink: Some(sink),
            })
            .await;

            match http_res {
                Ok(output) => {
                    if let Some(updated) = output.credentials_updated.as_ref() {
                        current_creds = Some(apply_credentials_updated(
                            current_creds.as_ref(),
                            params.account.auth_type,
                            updated,
                        ));
                    }
                    if output.is_ok() {
                        return Ok(SilentSyncStepResult::Succeeded { output });
                    }
                    if !params.manifest.supports_mode(WebPluginMode::Headless) {
                        if let Some(need) = output.need_interactive {
                            return Ok(SilentSyncStepResult::NeedInteractive {
                                need,
                                credentials: current_creds,
                            });
                        }
                        let msg = output
                            .result
                            .as_ref()
                            .and_then(|r| r.error_message.as_deref())
                            .unwrap_or("http sync failed");
                        return Err(AppError::External(sanitize_plugin_error_text(
                            msg,
                            current_creds.as_ref(),
                        )));
                    }
                }
                Err(InfraError::Cancelled(msg)) => {
                    return Err(AppError::Cancelled(msg));
                }
                Err(err) => {
                    if !params.manifest.supports_mode(WebPluginMode::Headless) {
                        return Err(AppError::Infra(err));
                    }
                }
            }
        }

        if cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(AppError::Cancelled("web sync cancelled".to_string()));
        }

        if !params.manifest.supports_mode(WebPluginMode::Headless) {
            return Ok(SilentSyncStepResult::NeedInteractive {
                need: WebPluginNeedInteractiveEvent {
                    reason: crate::backend::infrastructure::conversations::web_plugin_v2::WebPluginInteractiveReason::LoginRequired,
                    target_url: params.manifest.site_url.clone(),
                    message: Some("interactive mode required".to_string()),
                },
                credentials: current_creds,
            });
        }

        let locked = locked_engine_from_config(params.web_sync);
        let session: BrowserSession = self
            .browser_runtime()
            .open_headless(&params.account.id, locked.as_ref())
            .await
            .map_err(AppError::from)?;
        if cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            let _ = session.close().await;
            return Err(AppError::Cancelled("web sync cancelled".to_string()));
        }
        let cdp_endpoint = session.cdp_endpoint().to_string();
        if params.persist_realtime {
            persist_locked_browser_if_unset(
                self,
                &params.account.id,
                session.engine(),
                session.executable(),
            )
            .await?;
        }
        let sink = build_realtime_event_sink(
            self,
            &params.account.id,
            params.account.auth_type,
            current_creds.as_ref(),
            params.persist_realtime,
            params.task_ctx,
            params.stage_id,
        );
        let headless_res = run_web_plugin_v2(WebPluginV2RunOptions {
            manifest: params.manifest,
            action: WebPluginAction::Sync,
            mode: WebPluginMode::Headless,
            account_id: &params.account.id,
            site_id: &params.web_sync.site_id,
            target_url: None,
            cdp_endpoint: Some(&cdp_endpoint),
            credentials: current_creds.as_ref(),
            cursor: params.cursor,
            work_dir: params.work_dir,
            common_runtime_dir: Some(&common_dir),
            settings: &settings,
            timeout: None,
            cancellation: cancellation.as_ref(),
            event_sink: Some(sink),
        })
        .await;
        // 必须在进入任何交互阶段前立即终止无头进程并释放账号 Profile 锁。
        let _ = session.close().await;

        let output = headless_res.map_err(|err| match err {
            InfraError::Cancelled(msg) => AppError::Cancelled(msg),
            other => AppError::Infra(other),
        })?;
        if let Some(updated) = output.credentials_updated.as_ref() {
            current_creds = Some(apply_credentials_updated(
                current_creds.as_ref(),
                params.account.auth_type,
                updated,
            ));
        }
        if output.is_ok() {
            Ok(SilentSyncStepResult::Succeeded { output })
        } else if let Some(need) = output.need_interactive {
            Ok(SilentSyncStepResult::NeedInteractive {
                need,
                credentials: current_creds,
            })
        } else {
            let msg = output
                .result
                .as_ref()
                .and_then(|r| r.error_message.as_deref())
                .unwrap_or("headless sync failed");
            Err(AppError::External(sanitize_plugin_error_text(
                msg,
                current_creds.as_ref(),
            )))
        }
    }

    pub(crate) async fn persist_v2_sync_sessions_and_state(
        &self,
        account_id: &str,
        source: &ConversationStream,
        mode: ConversationSyncMode,
        dry_run: bool,
        output: &WebPluginV2RunOutput,
    ) -> AppResult<(
        crate::backend::store::ConversationImportResult,
        ConversationSourceReadResult,
    )> {
        let sessions: Vec<NormalizedConversationSession> =
            output.sessions.clone().unwrap_or_default();
        let read_result = ConversationSourceReadResult {
            discovered_session_count: sessions.len(),
            active_session_count: sessions.len(),
            skipped_session_count: 0,
            legacy_cards_upgraded: output.legacy_cards_upgraded,
            sessions,
            session_descriptors: Vec::new(),
            incremental: !matches!(mode, ConversationSyncMode::Full),
            session_failures: Vec::new(),
            session_warnings: Vec::new(),
        };

        let _import_guard = if !dry_run {
            Some(self.runtime.conversation_import_gate().lock().await)
        } else {
            None
        };
        let import_result = import_web_record_sessions_sqlx(
            self.db.pool(),
            self.tenant_id(),
            source,
            &read_result.sessions,
            dry_run,
        )
        .await
        .map_err(conversation_storage_error)?;

        if !dry_run {
            if let Some(new_cursor) = output.result.as_ref().and_then(|r| r.cursor.as_ref()) {
                self.save_source_sync_cursor(&source.id, new_cursor).await?;
            }
            let now = Utc::now().to_rfc3339();
            if let Some(mut config) =
                load_web_sync_config_sqlx(self.db.pool(), self.tenant_id(), account_id)
                    .await
                    .map_err(AppError::Store)?
            {
                config.last_synced_at = Some(now.clone());
                let mut tx = begin_immediate(self.db.pool())
                    .await
                    .map_err(AppError::Store)?;
                update_web_sync_config_sqlx_tx(&mut tx, self.tenant_id(), &config)
                    .await
                    .map_err(AppError::Store)?;
                tx.commit().await.map_err(AppError::Db)?;
            }
            if let Some(identity) = output.identity.as_ref() {
                persist_account_identity_if_present(self, account_id, identity).await?;
            }
            let account = self.require_account(account_id).await?;
            let status = if account.status == AccountStatus::Disabled {
                AccountStatus::Disabled
            } else {
                AccountStatus::Active
            };
            self.persist_account_verify_outcome(&account, status, None, None, None)
                .await?;
            self.runtime.notify_domain_events();
        }

        Ok((import_result, read_result))
    }

    pub async fn try_sync_web_account_via_v2_source(
        &self,
        source: &ConversationStream,
        mode: ConversationSyncMode,
        dry_run: bool,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<Option<Value>> {
        let Some(web_sync) =
            find_web_sync_config_by_source_sqlx(self.db.pool(), self.tenant_id(), &source.id)
                .await
                .map_err(AppError::Store)?
        else {
            return Ok(None);
        };
        // #346: web sync requires the site's plugin to be declared enabled in
        // `plugins.json`. The source rows still exist (they are removed by #351),
        // but participation follows the declaration read from disk on every call.
        if !self
            .load_plugin_enablement()
            .await?
            .is_adapter_enabled(&web_sync.site_id)
        {
            tracing::info!(
                action = "web_account.sync.skipped",
                site_id = %web_sync.site_id,
                account_id = %web_sync.account_id,
                reason = "plugin_disabled",
                "web account sync skipped because the plugin is not enabled in plugins.json"
            );
            return Ok(None);
        }
        let account = self.require_account(&web_sync.account_id).await?;
        if account.status != AccountStatus::Active {
            tracing::info!(
                action = "web_account.sync.skipped",
                site_id = %web_sync.site_id,
                account_id = %account.id,
                status = %account.status.as_str(),
                "web account sync skipped because the account is not Active"
            );
            return Ok(None);
        }
        let work_dir = self.resolve_source_work_dir(&web_sync).await;
        let Some(manifest) = self
            .resolve_web_plugin_for_site(&web_sync.site_id, work_dir.as_deref())
            .await?
        else {
            return Ok(None);
        };
        if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
            return Err(AppError::Cancelled(
                "conversation sync cancelled".to_string(),
            ));
        }

        let work_dir =
            work_dir.unwrap_or_else(|| self.web_account_work_dir(&web_sync.site_id, &account.id));
        let cursor = if matches!(mode, ConversationSyncMode::Full) {
            None
        } else {
            load_source_sync_cursor(source)
        };

        match self
            .run_silent_sync_levels(SilentSyncParams {
                account: &account,
                web_sync: &web_sync,
                manifest: &manifest,
                work_dir: &work_dir,
                cursor: cursor.as_ref(),
                persist_realtime: !dry_run,
                task_ctx: None,
                stage_id: None,
                cancellation,
            })
            .await?
        {
            SilentSyncStepResult::Succeeded { output } => {
                let (import_result, read_result) = self
                    .persist_v2_sync_sessions_and_state(&account.id, source, mode, dry_run, &output)
                    .await?;
                Ok(Some(conversation_sync_result_value(
                    import_result,
                    &read_result,
                    read_result.discovered_session_count,
                    mode,
                )))
            }
            SilentSyncStepResult::NeedInteractive { need, credentials } => {
                if dry_run {
                    let msg = need
                        .message
                        .as_deref()
                        .map(sanitize_plugin_error_message)
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| {
                            "interactive verification required (skipped in dry_run)".to_string()
                        });
                    return Err(AppError::External(msg));
                }
                if cancellation.is_some_and(CancellationToken::is_cancelled) {
                    return Err(AppError::Cancelled(
                        "conversation sync cancelled".to_string(),
                    ));
                }
                if !manifest.supports_mode(WebPluginMode::Interactive) {
                    self.mark_account_needs_reauth(
                        &account.id,
                        need.reason.account_error_code(),
                        need.message.as_deref(),
                    )
                    .await?;
                    let msg = need
                        .message
                        .as_deref()
                        .map(sanitize_plugin_error_message)
                        .filter(|m| !m.is_empty())
                        .unwrap_or_else(|| "interactive verification required".to_string());
                    return Err(AppError::External(msg));
                }
                let target_url = need
                    .target_url
                    .as_deref()
                    .or(manifest.site_url.as_deref())
                    .ok_or_else(|| {
                        AppError::External("interactive target_url is required".to_string())
                    })?;
                let locked = locked_engine_from_config(&web_sync);
                let settings = self.app_settings_value();
                match run_interactive_plugin_session(InteractiveSessionParams {
                    service: self,
                    manifest: &manifest,
                    action: WebPluginAction::Sync,
                    auth_type: account.auth_type,
                    account_id: &account.id,
                    site_id: &web_sync.site_id,
                    target_url,
                    locked_engine: locked.as_ref(),
                    credentials: credentials.as_ref(),
                    cursor: cursor.as_ref(),
                    work_dir: &work_dir,
                    settings: &settings,
                    persist_realtime: !dry_run,
                    task_ctx: None,
                    stage_id: None,
                    cancellation,
                })
                .await?
                {
                    InteractiveSessionOutcome::Completed { output, .. } if output.is_ok() => {
                        let (import_result, read_result) = self
                            .persist_v2_sync_sessions_and_state(
                                &account.id,
                                source,
                                mode,
                                dry_run,
                                &output,
                            )
                            .await?;
                        Ok(Some(conversation_sync_result_value(
                            import_result,
                            &read_result,
                            read_result.discovered_session_count,
                            mode,
                        )))
                    }
                    InteractiveSessionOutcome::Completed { output, .. } => {
                        let msg = output
                            .result
                            .as_ref()
                            .and_then(|r| r.error_message.as_deref())
                            .map(sanitize_plugin_error_message)
                            .filter(|m| !m.is_empty())
                            .unwrap_or_else(|| "interactive sync failed".to_string());
                        self.mark_account_needs_reauth(&account.id, "sync_failed", Some(&msg))
                            .await?;
                        Err(AppError::External(msg))
                    }
                    InteractiveSessionOutcome::UserClosed => {
                        self.mark_account_needs_reauth(
                            &account.id,
                            "user_cancelled",
                            Some("user closed verification window"),
                        )
                        .await?;
                        Err(AppError::Cancelled(
                            "user closed interactive window".to_string(),
                        ))
                    }
                    InteractiveSessionOutcome::TimedOut => {
                        self.mark_account_needs_reauth(
                            &account.id,
                            "interactive_timeout",
                            Some("interactive verification timed out"),
                        )
                        .await?;
                        Err(AppError::External(
                            "interactive verification timed out".to_string(),
                        ))
                    }
                    InteractiveSessionOutcome::Cancelled => Err(AppError::Cancelled(
                        "interactive sync cancelled".to_string(),
                    )),
                }
            }
        }
    }

    pub(crate) async fn resolve_source_work_dir(
        &self,
        web_sync: &WebSyncAccountConfig,
    ) -> Option<PathBuf> {
        let source = crate::backend::application::conversations::conversation_streams::load_source(
            self.db.pool(),
            self.tenant_id(),
            &web_sync.source_id,
        )
        .await
        .ok()
        .flatten()?;
        if source.location.contains("://") {
            return None;
        }
        let expanded = expand_path(&source.location).ok()?;
        Some(
            crate::backend::infrastructure::conversations::harvester::resolve_harvester_work_dir(
                &expanded,
            ),
        )
    }

    async fn save_source_sync_cursor(&self, source_id: &str, cursor: &Value) -> AppResult<()> {
        let Some(mut updated) =
            load_conversation_stream_sqlx(self.db.pool(), self.tenant_id(), source_id)
                .await
                .map_err(AppError::Store)?
        else {
            return Ok(());
        };
        let mut config_obj = updated
            .config_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|val| val.as_object().cloned())
            .unwrap_or_default();
        config_obj.insert("web_sync_cursor".to_string(), cursor.clone());
        updated.config_json = Some(Value::Object(config_obj).to_string());
        updated.updated_at = Utc::now().to_rfc3339();
        let mut tx = begin_immediate(self.db.pool())
            .await
            .map_err(AppError::Store)?;
        upsert_conversation_stream_sqlx_tx(&mut tx, self.tenant_id(), &updated)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        Ok(())
    }

    pub(crate) async fn mark_account_needs_reauth(
        &self,
        account_id: &str,
        error_code: &str,
        error_message: Option<&str>,
    ) -> AppResult<()> {
        let mut account = self.require_account(account_id).await?;
        if account.status != AccountStatus::Disabled {
            account.status = AccountStatus::NeedsReauth;
        }
        account.last_error_code = Some(error_code.to_string());
        account.last_error_message = error_message
            .map(sanitize_plugin_error_message)
            .filter(|m| !m.is_empty());
        account.updated_at = Utc::now().to_rfc3339();
        let mut tx = begin_immediate(self.db.pool())
            .await
            .map_err(AppError::Store)?;
        update_account_sqlx_tx(&mut tx, self.tenant_id(), &account)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        Ok(())
    }
}

pub(crate) fn load_source_sync_cursor(source: &ConversationStream) -> Option<Value> {
    source
        .config_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|val| val.get("web_sync_cursor").cloned())
        .filter(|val| !val.is_null())
}

#[cfg(test)]
#[path = "web_sync_orchestrator_tests.rs"]
mod tests;
