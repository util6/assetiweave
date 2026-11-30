use super::dto::{AccountVerifyResult, WebPluginWhoamiOutcome};
use super::params::AccountVerifyParams;
use super::web_takeover::{
    apply_credentials_updated, build_realtime_event_sink, locked_engine_from_config,
    persist_locked_browser_if_unset,
};
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{Account, AccountAuthType, AccountCredentialSnapshot, AccountStatus};
use crate::backend::infrastructure::browser_host::LockedBrowserEngine;
use crate::backend::infrastructure::conversations::web_plugin_v2::{
    run_web_plugin_v2, sanitize_plugin_error_message, WebPluginAction, WebPluginManifest,
    WebPluginMode, WebPluginV2RunOptions, WebPluginV2RunOutput,
};
use crate::backend::infrastructure::error::InfraError;
use crate::backend::infrastructure::path_utils::expand_path;
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, TaskContext, TaskHandle, TaskKind, TaskOutput,
    TaskSpec,
};
use crate::backend::store::{begin_immediate, update_account_sqlx_tx};
use chrono::Utc;
use std::path::Path;
use uuid::Uuid;

impl AppService {
    pub fn start_web_account_verify_task(
        &self,
        params: AccountVerifyParams,
    ) -> AppResult<TaskHandle<AccountVerifyResult>> {
        let account_id = params.account_id.trim().to_string();
        if account_id.is_empty() {
            return Err(AppError::Validation(
                "account_id must not be empty".to_string(),
            ));
        }
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::AUTH_VERIFY, "校验网页账号凭据与在线身份")
            .stage(stages::PERSIST_CREDENTIALS, "更新凭据与健康状态")
            .build();
        let spec = TaskSpec::global(
            TaskKind::WebAccountVerify,
            Some(format!("web-verify:{account_id}")),
        )
        .with_tenant_id(self.tenant_id())
        .with_title("验证网页账号")
        .with_conflict_policy(ConflictPolicy::Reject)
        .with_pipeline(pipeline);
        let service = self.clone();
        self.spawn_pipeline_task(spec, move |ctx| async move {
            let _auth_guard = ctx.enter_stage(stages::AUTH_VERIFY);
            let result = service
                .verify_account_with_context(params, Some(&ctx))
                .await
                .map_err(|err| {
                    crate::backend::infrastructure::error::InfraError::external(
                        sanitize_plugin_error_message(&err.to_string()),
                    )
                })?;
            drop(_auth_guard);
            let _persist_guard = ctx.enter_stage(stages::PERSIST_CREDENTIALS);
            Ok(TaskOutput::with_summary(result, "网页账号校验完成"))
        })
    }

    pub async fn probe_web_plugin_whoami(
        &self,
        site_id: &str,
        credentials: &AccountCredentialSnapshot,
        target_url: Option<&str>,
    ) -> AppResult<WebPluginWhoamiOutcome> {
        let manifest = self
            .resolve_web_plugin_for_site(site_id, None)
            .await?
            .ok_or_else(|| {
                AppError::NotFound(format!("v2 web plugin not configured for site: {site_id}"))
            })?;
        let (outcome, _) = self
            .execute_whoami_probe(
                &manifest,
                site_id,
                None,
                credentials,
                target_url,
                None,
                None,
            )
            .await?;
        Ok(outcome)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn execute_whoami_probe(
        &self,
        manifest: &WebPluginManifest,
        site_id: &str,
        locked: Option<&LockedBrowserEngine>,
        credentials: &AccountCredentialSnapshot,
        target_url: Option<&str>,
        task_ctx: Option<&TaskContext>,
        stage_id: Option<&str>,
    ) -> AppResult<(
        WebPluginWhoamiOutcome,
        Option<(
            crate::backend::infrastructure::browser_host::BrowserEngine,
            std::path::PathBuf,
        )>,
    )> {
        let probe_id = format!("probe-{}", Uuid::new_v4());
        let work_dir = self.web_account_work_dir(site_id, &probe_id);
        let outcome = self
            .execute_whoami_levels_with_browser(
                manifest,
                &probe_id,
                site_id,
                AccountAuthType::CookieJar,
                target_url,
                locked,
                Some(credentials),
                &work_dir,
                false,
                task_ctx,
                stage_id,
            )
            .await;
        let _ = std::fs::remove_dir_all(&work_dir);
        let _ = std::fs::remove_dir_all(self.browser_runtime().profiles_root().join(&probe_id));
        outcome
    }

    pub(crate) async fn verify_web_account_runtime(
        &self,
        account: &Account,
        task_ctx: Option<&TaskContext>,
    ) -> AppResult<Option<AccountVerifyResult>> {
        let Some(web_sync) = self.load_web_sync_optional(account).await? else {
            return Ok(None);
        };
        let work_dir = self.resolve_source_work_dir(&web_sync).await;
        let Some(manifest) = self
            .resolve_web_plugin_for_site(&web_sync.site_id, work_dir.as_deref())
            .await?
        else {
            return Ok(None);
        };

        let credentials = self
            .account_credential_store()
            .read(&account.id)
            .map_err(AppError::Infra)?;
        let profile_dir = expand_path(&web_sync.profile_stored_path).ok();
        let has_profile = profile_dir.as_ref().is_some_and(|dir| dir.is_dir());
        if credentials.as_ref().is_none_or(|c| !c.is_complete()) && !has_profile {
            let result = self
                .persist_account_verify_outcome(
                    account,
                    AccountStatus::NeedsReauth,
                    Some("credentials_missing".to_string()),
                    Some("no credential snapshot is stored for this account".to_string()),
                    None,
                )
                .await?;
            return Ok(Some(result));
        }

        let locked = locked_engine_from_config(&web_sync);
        let work_dir =
            work_dir.unwrap_or_else(|| self.web_account_work_dir(&web_sync.site_id, &account.id));
        let outcome = self
            .execute_whoami_levels(
                &manifest,
                &account.id,
                &web_sync.site_id,
                account.auth_type,
                None,
                locked.as_ref(),
                credentials.as_ref(),
                &work_dir,
                true,
                task_ctx,
                task_ctx.map(|_| stages::AUTH_VERIFY),
            )
            .await?;

        let (next_status, error_code, error_message) = if outcome.verified {
            (AccountStatus::Active, None, None)
        } else if let Some(need) = &outcome.need_interactive {
            (
                AccountStatus::NeedsReauth,
                Some(need.reason.account_error_code().to_string()),
                need.message.clone(),
            )
        } else {
            (
                AccountStatus::NeedsReauth,
                outcome
                    .error_code
                    .clone()
                    .or_else(|| Some("whoami_failed".to_string())),
                outcome.error_message.clone(),
            )
        };

        if let Some(updated_creds) = outcome.credentials.as_ref() {
            self.account_credential_store()
                .write(&account.id, updated_creds)
                .map_err(AppError::Infra)?;
        }

        let refreshed = self.require_account(&account.id).await?;
        let result = self
            .persist_account_verify_outcome(
                &refreshed,
                next_status,
                error_code,
                error_message,
                outcome.expires_at,
            )
            .await?;
        Ok(Some(result))
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_whoami_levels(
        &self,
        manifest: &WebPluginManifest,
        account_id: &str,
        site_id: &str,
        auth_type: AccountAuthType,
        target_url: Option<&str>,
        locked: Option<&LockedBrowserEngine>,
        credentials: Option<&AccountCredentialSnapshot>,
        work_dir: &Path,
        persist_realtime: bool,
        task_ctx: Option<&TaskContext>,
        stage_id: Option<&str>,
    ) -> AppResult<WebPluginWhoamiOutcome> {
        let (outcome, _) = self
            .execute_whoami_levels_with_browser(
                manifest,
                account_id,
                site_id,
                auth_type,
                target_url,
                locked,
                credentials,
                work_dir,
                persist_realtime,
                task_ctx,
                stage_id,
            )
            .await?;
        Ok(outcome)
    }

    #[allow(clippy::too_many_arguments)]
    async fn execute_whoami_levels_with_browser(
        &self,
        manifest: &WebPluginManifest,
        account_id: &str,
        site_id: &str,
        auth_type: AccountAuthType,
        target_url: Option<&str>,
        locked: Option<&LockedBrowserEngine>,
        credentials: Option<&AccountCredentialSnapshot>,
        work_dir: &Path,
        persist_realtime: bool,
        task_ctx: Option<&TaskContext>,
        stage_id: Option<&str>,
    ) -> AppResult<(
        WebPluginWhoamiOutcome,
        Option<(
            crate::backend::infrastructure::browser_host::BrowserEngine,
            std::path::PathBuf,
        )>,
    )> {
        let settings = self.app_settings_value();
        let common_dir = self.common_runtime_dir_path();
        let cancellation = task_ctx.map(TaskContext::cancellation);
        let mut current_creds = credentials.cloned();

        if manifest.supports_mode(WebPluginMode::Http) && current_creds.is_some() {
            let sink = build_realtime_event_sink(
                self,
                account_id,
                auth_type,
                current_creds.as_ref(),
                persist_realtime,
                task_ctx,
                stage_id,
            );
            let http_out = run_web_plugin_v2(WebPluginV2RunOptions {
                manifest,
                action: WebPluginAction::Whoami,
                mode: WebPluginMode::Http,
                account_id,
                site_id,
                target_url,
                cdp_endpoint: None,
                credentials: current_creds.as_ref(),
                cursor: None,
                work_dir,
                common_runtime_dir: Some(&common_dir),
                settings: &settings,
                timeout: None,
                cancellation: cancellation.as_ref(),
                event_sink: Some(sink),
            })
            .await;
            if let Ok(out) = http_out {
                if let Some(updated) = out.credentials_updated.as_ref() {
                    current_creds = Some(apply_credentials_updated(
                        current_creds.as_ref(),
                        auth_type,
                        updated,
                    ));
                }
                if out.is_ok() || !manifest.supports_mode(WebPluginMode::Headless) {
                    return Ok((whoami_outcome_from_output(&out, current_creds), None));
                }
            } else if let Err(InfraError::Cancelled(msg)) = http_out {
                return Err(AppError::Cancelled(msg));
            } else if let Err(err) = http_out {
                if !manifest.supports_mode(WebPluginMode::Headless) {
                    return Err(AppError::Infra(err));
                }
            }
        }

        if !manifest.supports_mode(WebPluginMode::Headless) {
            return Ok((
                WebPluginWhoamiOutcome {
                    verified: false,
                    account_identifier: None,
                    display_name: None,
                    avatar_url: None,
                    expires_at: None,
                    credentials: current_creds,
                    need_interactive: None,
                    error_code: Some("no_supported_mode".to_string()),
                    error_message: Some(
                        "plugin does not support http or headless whoami".to_string(),
                    ),
                },
                None,
            ));
        }

        let session = self
            .browser_runtime()
            .open_headless(account_id, locked)
            .await
            .map_err(AppError::from)?;
        let session_engine = session.engine();
        let session_executable = session.executable().to_path_buf();
        let cdp_endpoint = session.cdp_endpoint().to_string();
        if persist_realtime {
            persist_locked_browser_if_unset(self, account_id, session_engine, &session_executable)
                .await?;
        }
        let sink = build_realtime_event_sink(
            self,
            account_id,
            auth_type,
            current_creds.as_ref(),
            persist_realtime,
            task_ctx,
            stage_id,
        );
        let run_res = run_web_plugin_v2(WebPluginV2RunOptions {
            manifest,
            action: WebPluginAction::Whoami,
            mode: WebPluginMode::Headless,
            account_id,
            site_id,
            target_url,
            cdp_endpoint: Some(&cdp_endpoint),
            credentials: current_creds.as_ref(),
            cursor: None,
            work_dir,
            common_runtime_dir: Some(&common_dir),
            settings: &settings,
            timeout: None,
            cancellation: cancellation.as_ref(),
            event_sink: Some(sink),
        })
        .await;
        let _ = session.close().await;

        let out = run_res.map_err(|err| match err {
            InfraError::Cancelled(msg) => AppError::Cancelled(msg),
            other => AppError::Infra(other),
        })?;
        if let Some(updated) = out.credentials_updated.as_ref() {
            current_creds = Some(apply_credentials_updated(
                current_creds.as_ref(),
                auth_type,
                updated,
            ));
        }
        Ok((
            whoami_outcome_from_output(&out, current_creds),
            Some((session_engine, session_executable)),
        ))
    }

    pub(crate) async fn persist_account_verify_outcome(
        &self,
        account: &Account,
        assessed_status: AccountStatus,
        error_code: Option<String>,
        message: Option<String>,
        expires_at: Option<String>,
    ) -> AppResult<AccountVerifyResult> {
        let mut updated = account.clone();
        let status = if updated.status == AccountStatus::Disabled {
            AccountStatus::Disabled
        } else {
            assessed_status
        };
        let now = Utc::now().to_rfc3339();
        updated.status = status;
        updated.last_verified_at = Some(now.clone());
        if expires_at.is_some() {
            updated.expires_at = expires_at;
        }
        let sanitized_message = message
            .map(|msg| sanitize_plugin_error_message(&msg))
            .filter(|msg| !msg.is_empty());
        updated.last_error_code = error_code.clone();
        updated.last_error_message = sanitized_message.clone();
        updated.updated_at = now;
        let mut tx = begin_immediate(self.db.pool())
            .await
            .map_err(AppError::Store)?;
        update_account_sqlx_tx(&mut tx, self.tenant_id(), &updated)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        Ok(AccountVerifyResult {
            account_id: updated.id,
            status,
            verified: error_code.is_none(),
            error_code,
            message: sanitized_message,
        })
    }
}

fn whoami_outcome_from_output(
    out: &WebPluginV2RunOutput,
    credentials: Option<AccountCredentialSnapshot>,
) -> WebPluginWhoamiOutcome {
    let error_code = out.result.as_ref().and_then(|r| r.error_code.clone());
    let error_message = out.result.as_ref().and_then(|r| r.error_message.clone());
    WebPluginWhoamiOutcome {
        verified: out.is_ok(),
        account_identifier: out
            .identity
            .as_ref()
            .and_then(|i| i.account_identifier.clone()),
        display_name: out.identity.as_ref().and_then(|i| i.display_name.clone()),
        avatar_url: out.identity.as_ref().and_then(|i| i.avatar_url.clone()),
        expires_at: out.identity.as_ref().and_then(|i| i.expires_at.clone()),
        credentials,
        need_interactive: out.need_interactive.clone(),
        error_code,
        error_message,
    }
}

#[cfg(test)]
#[path = "web_verify_tests.rs"]
mod tests;
