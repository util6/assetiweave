use super::dto::WebAccountLoginResult;
use super::params::WebAccountLoginParams;
use super::web_takeover::{
    apply_credentials_updated, locked_engine_from_config, run_interactive_plugin_session,
    to_web_browser_engine, InteractiveSessionOutcome, InteractiveSessionParams,
};
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{
    provider_for_site_id, Account, AccountAuthType, AccountCredentialSnapshot, AccountDomain,
    AccountStatus, ConversationSource, ConversationSourceKind, WebSyncAccountConfig,
    DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
};
use crate::backend::infrastructure::browser_host::BrowserEngine;
use crate::backend::infrastructure::conversations::web_plugin_v2::{
    sanitize_plugin_error_message, WebPluginAction, WebPluginV2RunOutput,
};
use crate::backend::infrastructure::path_utils::normalize_std_path_for_storage;
use crate::backend::infrastructure::tasks::{
    stages, ConflictPolicy, PipelineDescriptor, TaskContext, TaskHandle, TaskKind, TaskOutput,
    TaskSpec,
};
use crate::backend::store::{
    begin_immediate, find_web_account_by_identifier_sqlx, insert_account_sqlx_tx,
    insert_web_sync_config_sqlx_tx, load_web_sync_config_sqlx, update_account_sqlx_tx,
    update_web_sync_config_sqlx_tx, upsert_conversation_source_sqlx_tx,
};
use chrono::Utc;
use std::path::Path;
use uuid::Uuid;

impl AppService {
    pub fn start_web_account_login(
        &self,
        params: WebAccountLoginParams,
    ) -> AppResult<TaskHandle<WebAccountLoginResult>> {
        let site_id = params.site_id.trim().to_string();
        if site_id.is_empty() {
            return Err(AppError::Validation(
                "site_id must not be empty".to_string(),
            ));
        }
        let dedup_key = params
            .account_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(|id| format!("web-login:{site_id}:{id}"));
        let pipeline = PipelineDescriptor::builder()
            .stage(stages::LAUNCH_BROWSER, "启动受管浏览器窗口")
            .stage(stages::AUTH_VERIFY, "等待登录并验证身份")
            .stage(stages::PERSIST_CREDENTIALS, "原子保存凭据与账号")
            .stage(stages::FINALIZE, "完成登录")
            .build();
        let spec = TaskSpec::global(TaskKind::WebAccountLogin, dedup_key)
            .with_tenant_id(self.tenant_id())
            .with_title(format!("登录 {site_id}"))
            .with_conflict_policy(ConflictPolicy::Reject)
            .with_pipeline(pipeline);
        let service = self.clone();
        self.spawn_pipeline_task(spec, move |ctx| async move {
            let result = service
                .execute_web_account_login(params, Some(&ctx))
                .await
                .map_err(|err| {
                    crate::backend::infrastructure::error::InfraError::external(
                        sanitize_plugin_error_message(&err.to_string()),
                    )
                })?;
            Ok(TaskOutput::with_summary(result, "网页账号登录完成"))
        })
    }

    pub async fn execute_web_account_login(
        &self,
        params: WebAccountLoginParams,
        task_ctx: Option<&TaskContext>,
    ) -> AppResult<WebAccountLoginResult> {
        let site_id = params.site_id.trim().to_string();
        if site_id.is_empty() {
            return Err(AppError::Validation(
                "site_id must not be empty".to_string(),
            ));
        }
        let manifest = self
            .resolve_web_plugin_for_site(&site_id, None)
            .await?
            .ok_or_else(|| {
                AppError::NotFound(format!("v2 web plugin not found for site: {site_id}"))
            })?;
        let target_url = params
            .target_url
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .or_else(|| manifest.site_url.clone())
            .ok_or_else(|| {
                AppError::Validation(format!("site_url is required to log into {site_id}"))
            })?;

        let existing_target = match params.account_id.as_deref() {
            Some(id) => {
                let acc = self.require_account(id).await?;
                let cfg = self.load_web_sync_optional(&acc).await?;
                Some((acc, cfg))
            }
            None => None,
        };
        let candidate_id = existing_target
            .as_ref()
            .map(|(acc, _)| acc.id.clone())
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let is_new_candidate = existing_target.is_none();
        let locked = existing_target
            .as_ref()
            .and_then(|(_, cfg)| cfg.as_ref())
            .and_then(locked_engine_from_config);
        let initial_creds = if existing_target.is_some() {
            self.account_credential_store()
                .read(&candidate_id)
                .map_err(AppError::Infra)?
        } else {
            None
        };
        let work_dir = self.web_account_work_dir(&site_id, &candidate_id);
        let settings = self.app_settings_value();

        let launch_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::LAUNCH_BROWSER));
        drop(launch_guard);
        let auth_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::AUTH_VERIFY));
        let auth_type = existing_target
            .as_ref()
            .map(|(acc, _)| acc.auth_type)
            .unwrap_or(AccountAuthType::BrowserProfile);
        let outcome = run_interactive_plugin_session(InteractiveSessionParams {
            service: self,
            manifest: &manifest,
            action: WebPluginAction::Login,
            auth_type,
            account_id: &candidate_id,
            site_id: &site_id,
            target_url: &target_url,
            locked_engine: locked.as_ref(),
            credentials: initial_creds.as_ref(),
            cursor: None,
            work_dir: &work_dir,
            settings: &settings,
            persist_realtime: !is_new_candidate,
            task_ctx,
            stage_id: Some(stages::AUTH_VERIFY),
            cancellation: None,
        })
        .await;
        drop(auth_guard);

        let (output, engine, executable) = match outcome? {
            InteractiveSessionOutcome::Completed {
                output,
                engine,
                executable,
            } => (output, engine, executable),
            InteractiveSessionOutcome::UserClosed => {
                if is_new_candidate {
                    let _ = std::fs::remove_dir_all(
                        self.runtime.config().web_profiles_root.join(&candidate_id),
                    );
                }
                return Err(AppError::Cancelled(
                    "login window closed by user".to_string(),
                ));
            }
            InteractiveSessionOutcome::TimedOut => {
                if is_new_candidate {
                    let _ = std::fs::remove_dir_all(
                        self.runtime.config().web_profiles_root.join(&candidate_id),
                    );
                }
                return Err(AppError::External("login window timed out".to_string()));
            }
            InteractiveSessionOutcome::Cancelled => {
                if is_new_candidate {
                    let _ = std::fs::remove_dir_all(
                        self.runtime.config().web_profiles_root.join(&candidate_id),
                    );
                }
                return Err(AppError::Cancelled("login cancelled".to_string()));
            }
        };

        if !output.is_ok() {
            if is_new_candidate {
                let _ = std::fs::remove_dir_all(
                    self.runtime.config().web_profiles_root.join(&candidate_id),
                );
            }
            let msg = output
                .result
                .as_ref()
                .and_then(|r| r.error_message.as_deref())
                .map(sanitize_plugin_error_message)
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "login plugin did not report ok".to_string());
            return Err(AppError::External(msg));
        }

        let _persist_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::PERSIST_CREDENTIALS));
        let finalized = self
            .finalize_login_account(
                &site_id,
                params.account_id.as_deref(),
                &candidate_id,
                params.display_name.as_deref(),
                params.keep_alive_enabled,
                engine,
                &executable,
                initial_creds.as_ref(),
                &output,
            )
            .await?;
        let _finalize_guard = task_ctx.map(|ctx| ctx.enter_stage(stages::FINALIZE));
        Ok(finalized)
    }

    #[allow(clippy::too_many_arguments)]
    async fn finalize_login_account(
        &self,
        site_id: &str,
        explicit_account_id: Option<&str>,
        candidate_id: &str,
        requested_display_name: Option<&str>,
        keep_alive_enabled: bool,
        engine: BrowserEngine,
        executable: &Path,
        initial_creds: Option<&AccountCredentialSnapshot>,
        output: &WebPluginV2RunOutput,
    ) -> AppResult<WebAccountLoginResult> {
        let now = Utc::now().to_rfc3339();
        let identifier = output
            .identity
            .as_ref()
            .and_then(|i| i.account_identifier.as_deref())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let dedup_existing = if explicit_account_id.is_none() {
            if let Some(ident) = identifier.as_deref() {
                find_web_account_by_identifier_sqlx(
                    self.db.pool(),
                    self.tenant_id(),
                    site_id,
                    ident,
                )
                .await
                .map_err(AppError::Store)?
            } else {
                None
            }
        } else {
            None
        };

        let existing_account = match explicit_account_id {
            Some(id) => Some(self.require_account(id).await?),
            None => dedup_existing,
        };

        let creds_snapshot = output.credentials_updated.as_ref().map(|updated| {
            apply_credentials_updated(initial_creds, AccountAuthType::BrowserProfile, updated)
        });
        let stored_binary = normalize_std_path_for_storage(executable)?;

        if let Some(mut account) = existing_account {
            if let Some(ident) = identifier {
                account.account_identifier = Some(ident);
            }
            if let Some(id_evt) = output.identity.as_ref() {
                if let Some(name) = id_evt
                    .display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    account.display_name = name.to_string();
                }
                if let Some(avatar) = id_evt
                    .avatar_url
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    account.avatar_url = Some(avatar.to_string());
                }
                if let Some(expires) = id_evt
                    .expires_at
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    account.expires_at = Some(expires.to_string());
                }
            }
            if account.status != AccountStatus::Disabled {
                account.status = AccountStatus::Active;
            }
            account.last_verified_at = Some(now.clone());
            account.last_error_code = None;
            account.last_error_message = None;
            account.updated_at = now;

            if let Some(snapshot) = creds_snapshot.as_ref() {
                self.account_credential_store()
                    .write(&account.id, snapshot)
                    .map_err(AppError::Infra)?;
            }
            let mut config =
                load_web_sync_config_sqlx(self.db.pool(), self.tenant_id(), &account.id)
                    .await
                    .map_err(AppError::Store)?
                    .ok_or_else(|| {
                        AppError::NotFound(format!("web config missing for {}", account.id))
                    })?;
            if config.browser_engine.is_none() {
                config.browser_engine = Some(to_web_browser_engine(engine));
                config.browser_binary_stored_path = Some(stored_binary);
            }
            let mut tx = begin_immediate(self.db.pool())
                .await
                .map_err(AppError::Store)?;
            update_account_sqlx_tx(&mut tx, self.tenant_id(), &account)
                .await
                .map_err(AppError::Store)?;
            update_web_sync_config_sqlx_tx(&mut tx, self.tenant_id(), &config)
                .await
                .map_err(AppError::Store)?;
            tx.commit().await.map_err(AppError::Db)?;
            if account.id != candidate_id {
                let _ = std::fs::remove_dir_all(
                    self.runtime.config().web_profiles_root.join(candidate_id),
                );
            }
            return Ok(WebAccountLoginResult {
                account: self.get_account(&account.id).await?,
                created: false,
            });
        }

        let display_name = output
            .identity
            .as_ref()
            .and_then(|i| i.display_name.as_deref())
            .or(requested_display_name)
            .or(identifier.as_deref())
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(site_id)
            .to_string();

        let account = Account {
            id: candidate_id.to_string(),
            domain: AccountDomain::Web,
            provider: provider_for_site_id(site_id),
            auth_type: AccountAuthType::BrowserProfile,
            display_name: display_name.clone(),
            account_identifier: identifier,
            avatar_url: output.identity.as_ref().and_then(|i| i.avatar_url.clone()),
            status: AccountStatus::Active,
            last_verified_at: Some(now.clone()),
            expires_at: output.identity.as_ref().and_then(|i| i.expires_at.clone()),
            last_error_code: None,
            last_error_message: None,
            metadata_json: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let profile_stored_path = normalize_std_path_for_storage(
            &self.runtime.config().web_profiles_root.join(&account.id),
        )?;
        let source_location =
            normalize_std_path_for_storage(&self.web_account_work_dir(site_id, &account.id))?;
        let source = ConversationSource {
            id: format!("{site_id}-{}", account.id),
            adapter_id: site_id.to_string(),
            name: format!("{display_name} · {site_id}"),
            kind: ConversationSourceKind::Directory,
            location: source_location,
            config_json: None,
            enabled: true,
            last_synced_at: None,
            last_sync_status: None,
            created_at: now.clone(),
            updated_at: now,
        };
        let config = WebSyncAccountConfig {
            account_id: account.id.clone(),
            site_id: site_id.to_string(),
            browser_engine: Some(to_web_browser_engine(engine)),
            browser_binary_stored_path: Some(stored_binary),
            profile_stored_path,
            source_id: source.id.clone(),
            keep_alive_enabled,
            keep_alive_interval_hours: DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
            last_synced_at: None,
        };

        if let Some(snapshot) = creds_snapshot.as_ref() {
            self.account_credential_store()
                .write(&account.id, snapshot)
                .map_err(AppError::Infra)?;
        }
        let committed = async {
            let mut tx = begin_immediate(self.db.pool())
                .await
                .map_err(AppError::Store)?;
            insert_account_sqlx_tx(&mut tx, self.tenant_id(), &account)
                .await
                .map_err(AppError::Store)?;
            upsert_conversation_source_sqlx_tx(&mut tx, self.tenant_id(), &source)
                .await
                .map_err(AppError::Store)?;
            insert_web_sync_config_sqlx_tx(&mut tx, self.tenant_id(), &config)
                .await
                .map_err(AppError::Store)?;
            tx.commit().await.map_err(AppError::Db)?;
            Ok::<(), AppError>(())
        }
        .await;
        if let Err(err) = committed {
            if creds_snapshot.is_some() {
                let _ = self.account_credential_store().delete(&account.id);
            }
            return Err(err);
        }

        Ok(WebAccountLoginResult {
            account: self.get_account(&account.id).await?,
            created: true,
        })
    }
}

#[cfg(test)]
#[path = "web_login_tests.rs"]
mod tests;
