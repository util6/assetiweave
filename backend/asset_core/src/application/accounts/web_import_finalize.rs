use super::dto::{
    AccountView, WebAccountBrowserImportItemResult, WebAccountImportItemStatus,
    WebPluginWhoamiOutcome,
};
use super::params::clean_optional;
use super::web_takeover::to_web_browser_engine;
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{
    provider_for_site_id, Account, AccountAuthType, AccountCredentialSnapshot, AccountDomain,
    AccountStatus, ConversationSource, ConversationSourceKind, CredentialCookie,
    CredentialCookieJar, WebSyncAccountConfig, DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
};
use crate::backend::infrastructure::browser_host::{BrowserEngine, BrowserProfileLayout};
use crate::backend::infrastructure::conversations::web_plugin_v2::{
    sanitize_plugin_error_text, WebPluginManifest,
};
use crate::backend::infrastructure::path_utils::{expand_path, normalize_std_path_for_storage};
use crate::backend::infrastructure::system_browser::{
    BrowserCookie, BrowserEngine as SystemBrowserEngine, BrowserReadError, CookieJar,
    CookieSameSite,
};
use crate::backend::store::{
    begin_immediate, find_web_account_by_identifier_sqlx, insert_account_sqlx_tx,
    insert_web_sync_config_sqlx_tx, load_web_sync_config_sqlx,
    set_conversation_source_enabled_sqlx_tx, update_account_sqlx_tx,
    update_web_sync_config_sqlx_tx, upsert_conversation_source_sqlx_tx,
};
use chrono::Utc;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) struct ImportedAccountSpec<'a> {
    pub site_id: &'a str,
    pub outcome: &'a WebPluginWhoamiOutcome,
    pub credentials: AccountCredentialSnapshot,
    pub preferred_engine: Option<BrowserEngine>,
    pub preferred_executable: Option<&'a Path>,
    pub fallback_display_name: Option<&'a str>,
    pub keep_alive_enabled: bool,
}

impl AppService {
    /// 统一的导入落地与幂等去重合并管道：
    /// 1. 按 `(tenant_id, domain = web, site_id, account_identifier)` 查重；
    /// 2. 命中既有账号则原子刷新凭据、身份与 `active` 状态（不重复建来源）；
    /// 3. 未命中则创建账号、锁定浏览器内核、建立 1:1 对话来源并初始化隔离 Profile 目录。
    pub(super) async fn finalize_imported_web_account(
        &self,
        spec: ImportedAccountSpec<'_>,
    ) -> AppResult<(AccountView, bool)> {
        let now = Utc::now().to_rfc3339();
        let identifier = clean_optional(spec.outcome.account_identifier.clone());
        let existing_account = match identifier.as_deref() {
            Some(ident) => find_web_account_by_identifier_sqlx(
                self.db.pool(),
                self.tenant_id(),
                spec.site_id,
                ident,
            )
            .await
            .map_err(AppError::Store)?,
            None => None,
        };

        if let Some(account) = existing_account {
            return self
                .merge_existing_imported_account(account, identifier, spec, now)
                .await;
        }
        self.create_new_imported_account(identifier, spec, now)
            .await
    }

    async fn merge_existing_imported_account(
        &self,
        mut account: Account,
        identifier: Option<String>,
        spec: ImportedAccountSpec<'_>,
        now: String,
    ) -> AppResult<(AccountView, bool)> {
        if let Some(ident) = identifier {
            account.account_identifier = Some(ident);
        }
        if let Some(name) = clean_optional(spec.outcome.display_name.clone()) {
            account.display_name = name;
        }
        if let Some(avatar) = clean_optional(spec.outcome.avatar_url.clone()) {
            account.avatar_url = Some(avatar);
        }
        if let Some(expires) = clean_optional(spec.outcome.expires_at.clone()) {
            account.expires_at = Some(expires);
        }
        account.status = AccountStatus::Active;
        account.last_verified_at = Some(now.clone());
        account.last_error_code = None;
        account.last_error_message = None;
        account.updated_at = now.clone();

        let mut config = load_web_sync_config_sqlx(self.db.pool(), self.tenant_id(), &account.id)
            .await
            .map_err(AppError::Store)?
            .ok_or_else(|| {
                AppError::NotFound(format!("web sync config missing for {}", account.id))
            })?;

        ensure_account_profile_dir(&config.profile_stored_path)?;
        if config.browser_engine.is_none() {
            let (resolved_engine, resolved_binary) = self
                .resolve_browser_lock(spec.preferred_engine, spec.preferred_executable)
                .await?;
            config.browser_engine = resolved_engine.map(to_web_browser_engine);
            config.browser_binary_stored_path = resolved_binary;
        } else if config.browser_binary_stored_path.is_none() {
            if let Some(exec) = spec.preferred_executable {
                config.browser_binary_stored_path = Some(normalize_std_path_for_storage(exec)?);
            }
        }

        let mut creds_to_write = spec.credentials;
        creds_to_write.auth_type = account.auth_type;
        let cred_store = self.account_credential_store();
        let previous_creds = cred_store.read(&account.id).map_err(AppError::Infra)?;
        cred_store
            .write(&account.id, &creds_to_write)
            .map_err(AppError::Infra)?;

        let tenant_id = self.tenant_id();
        let committed = async {
            let mut tx = begin_immediate(self.db.pool())
                .await
                .map_err(AppError::Store)?;
            update_account_sqlx_tx(&mut tx, tenant_id, &account)
                .await
                .map_err(AppError::Store)?;
            update_web_sync_config_sqlx_tx(&mut tx, tenant_id, &config)
                .await
                .map_err(AppError::Store)?;
            set_conversation_source_enabled_sqlx_tx(
                &mut tx,
                tenant_id,
                &config.source_id,
                true,
                &now,
            )
            .await
            .map_err(AppError::Store)?;
            tx.commit().await.map_err(AppError::Db)?;
            Ok::<(), AppError>(())
        }
        .await;

        if let Err(err) = committed {
            match previous_creds {
                Some(prev) => {
                    let _ = cred_store.write(&account.id, &prev);
                }
                None => {
                    let _ = cred_store.delete(&account.id);
                }
            }
            return Err(err);
        }

        self.runtime.notify_domain_events();
        Ok((self.get_account(&account.id).await?, false))
    }

    async fn create_new_imported_account(
        &self,
        identifier: Option<String>,
        spec: ImportedAccountSpec<'_>,
        now: String,
    ) -> AppResult<(AccountView, bool)> {
        let account_id = Uuid::new_v4().to_string();
        let display_name = clean_optional(spec.outcome.display_name.clone())
            .or_else(|| {
                spec.fallback_display_name
                    .and_then(|v| clean_optional(Some(v.to_string())))
            })
            .or_else(|| identifier.clone())
            .unwrap_or_else(|| spec.site_id.to_string());

        let (resolved_engine, resolved_binary) = self
            .resolve_browser_lock(spec.preferred_engine, spec.preferred_executable)
            .await?;

        let profile_layout = BrowserProfileLayout::new(self.browser_runtime().profiles_root());
        let profile_dir = profile_layout
            .ensure_account_dir(&account_id)
            .map_err(AppError::from)?;
        let profile_stored_path = normalize_std_path_for_storage(&profile_dir)?;

        let account = Account {
            id: account_id.clone(),
            domain: AccountDomain::Web,
            provider: provider_for_site_id(spec.site_id),
            auth_type: AccountAuthType::CookieJar,
            display_name: display_name.clone(),
            account_identifier: identifier,
            avatar_url: clean_optional(spec.outcome.avatar_url.clone()),
            status: AccountStatus::Active,
            last_verified_at: Some(now.clone()),
            expires_at: clean_optional(spec.outcome.expires_at.clone()),
            last_error_code: None,
            last_error_message: None,
            metadata_json: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };

        let source_location =
            normalize_std_path_for_storage(&self.web_account_work_dir(spec.site_id, &account.id))?;
        let source = ConversationSource {
            id: format!("{}-{}", spec.site_id, account.id),
            adapter_id: spec.site_id.to_string(),
            name: format!("{display_name} · {}", spec.site_id),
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
            site_id: spec.site_id.to_string(),
            browser_engine: resolved_engine.map(to_web_browser_engine),
            browser_binary_stored_path: resolved_binary,
            profile_stored_path,
            source_id: source.id.clone(),
            keep_alive_enabled: spec.keep_alive_enabled,
            keep_alive_interval_hours: DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
            last_synced_at: None,
        };

        let mut creds_to_write = spec.credentials;
        creds_to_write.auth_type = AccountAuthType::CookieJar;
        let cred_store = self.account_credential_store();
        cred_store
            .write(&account.id, &creds_to_write)
            .map_err(AppError::Infra)?;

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
            let _ = cred_store.delete(&account.id);
            let _ = std::fs::remove_dir_all(&profile_dir);
            return Err(err);
        }

        self.runtime.notify_domain_events();
        Ok((self.get_account(&account.id).await?, true))
    }

    async fn resolve_browser_lock(
        &self,
        preferred_engine: Option<BrowserEngine>,
        preferred_executable: Option<&Path>,
    ) -> AppResult<(Option<BrowserEngine>, Option<String>)> {
        if let Some(exec) = preferred_executable {
            let stored = normalize_std_path_for_storage(exec)?;
            return Ok((preferred_engine, Some(stored)));
        }
        if let Some(engine) = preferred_engine {
            let stored = self
                .browser_runtime()
                .resolve_installation_for_engine(engine)
                .await
                .ok()
                .flatten()
                .map(|inst| inst.stored_path);
            return Ok((Some(engine), stored));
        }
        match self.browser_runtime().resolve_browser(None).await {
            Ok(resolved) => Ok((
                Some(resolved.installation.engine),
                Some(resolved.installation.stored_path),
            )),
            Err(_) => Ok((None, None)),
        }
    }
}

pub(super) fn map_system_engine_to_host(engine: SystemBrowserEngine) -> BrowserEngine {
    match engine {
        SystemBrowserEngine::Chrome => BrowserEngine::Chrome,
        SystemBrowserEngine::Edge => BrowserEngine::Edge,
    }
}

pub(super) fn map_web_engine_to_system(
    engine: crate::backend::domain::WebBrowserEngine,
) -> SystemBrowserEngine {
    match engine {
        crate::backend::domain::WebBrowserEngine::Chrome => SystemBrowserEngine::Chrome,
        crate::backend::domain::WebBrowserEngine::Edge => SystemBrowserEngine::Edge,
    }
}

pub(super) fn resolve_site_target_domains(manifest: &WebPluginManifest) -> Vec<String> {
    if !manifest.target_domains.is_empty() {
        return manifest.target_domains.clone();
    }
    manifest
        .site_url
        .as_deref()
        .and_then(extract_url_host)
        .map(|host| vec![host])
        .unwrap_or_default()
}

pub(super) fn resolve_default_domain(manifest: &WebPluginManifest) -> Option<String> {
    manifest
        .site_url
        .as_deref()
        .and_then(extract_url_host)
        .or_else(|| manifest.target_domains.first().cloned())
}

fn extract_url_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let without_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let authority = without_scheme.split(['/', '?', '#']).next()?.trim();
    let host_only = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    let host = host_only
        .split(':')
        .next()
        .unwrap_or(host_only)
        .trim()
        .trim_start_matches('.');
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

pub(super) fn build_cookie_snapshot(
    jar: &CookieJar,
    user_agent: Option<&str>,
) -> AccountCredentialSnapshot {
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.user_agent = user_agent
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    snapshot.cookie_jar = Some(CredentialCookieJar {
        cookies: jar.iter().map(browser_cookie_to_credential).collect(),
    });
    snapshot
}

fn browser_cookie_to_credential(cookie: &BrowserCookie) -> CredentialCookie {
    let same_site = match cookie.same_site() {
        CookieSameSite::Unspecified => None,
        CookieSameSite::NoRestriction => Some("None".to_string()),
        CookieSameSite::Lax => Some("Lax".to_string()),
        CookieSameSite::Strict => Some("Strict".to_string()),
    };
    CredentialCookie {
        name: cookie.name().to_string(),
        value: cookie.value().to_string(),
        domain: cookie.domain().to_string(),
        path: Some(cookie.path().to_string()),
        expires_at: cookie.expires_at().map(|dt| dt.to_rfc3339()),
        http_only: cookie.http_only(),
        secure: cookie.secure(),
        same_site,
    }
}

fn ensure_account_profile_dir(stored_path: &str) -> AppResult<PathBuf> {
    let path = expand_path(stored_path).map_err(AppError::Infra)?;
    std::fs::create_dir_all(&path).map_err(AppError::Io)?;
    Ok(path)
}

pub(super) fn is_profile_level_browser_error(error: &BrowserReadError) -> bool {
    matches!(
        error,
        BrowserReadError::BrowserRootsMissing
            | BrowserReadError::NoBrowserProfilesFound
            | BrowserReadError::BrowserRootMissing { .. }
            | BrowserReadError::LocalStateUnreadable { .. }
            | BrowserReadError::LocalStateInvalid { .. }
            | BrowserReadError::ProfileNotFound { .. }
            | BrowserReadError::InvalidProfileId
            | BrowserReadError::CookieDatabaseMissing { .. }
            | BrowserReadError::CookieDatabaseUnreadable { .. }
            | BrowserReadError::PermissionDenied
            | BrowserReadError::CookieDatabaseLocked
            | BrowserReadError::DecryptionFailed { .. }
            | BrowserReadError::KeyUnavailable { .. }
            | BrowserReadError::UnsupportedCookieEncryption { .. }
    )
}

pub(super) fn sanitize_app_error(
    err: AppError,
    creds: Option<&AccountCredentialSnapshot>,
) -> AppError {
    match err {
        AppError::Domain {
            code,
            message,
            retryable,
            details,
        } => AppError::Domain {
            code,
            message: sanitize_plugin_error_text(&message, creds),
            retryable,
            details,
        },
        AppError::Cancelled(msg) => AppError::Cancelled(sanitize_plugin_error_text(&msg, creds)),
        AppError::Validation(msg) => AppError::Validation(sanitize_plugin_error_text(&msg, creds)),
        AppError::NotFound(msg) => AppError::NotFound(sanitize_plugin_error_text(&msg, creds)),
        AppError::Conflict(msg) => AppError::Conflict(sanitize_plugin_error_text(&msg, creds)),
        other => AppError::External(sanitize_plugin_error_text(&other.to_string(), creds)),
    }
}

pub(super) fn whoami_failure_to_app_error(
    outcome: &WebPluginWhoamiOutcome,
    creds: Option<&AccountCredentialSnapshot>,
) -> AppError {
    if let Some(need) = outcome.need_interactive.as_ref() {
        let code = need.reason.account_error_code().to_string();
        let raw_msg = need
            .message
            .as_deref()
            .unwrap_or("site requires interactive verification or re-login");
        return AppError::Domain {
            code,
            message: sanitize_plugin_error_text(raw_msg, creds),
            retryable: false,
            details: None,
        };
    }
    let code = outcome
        .error_code
        .clone()
        .unwrap_or_else(|| "whoami_failed".to_string());
    let raw_msg = outcome
        .error_message
        .as_deref()
        .unwrap_or("credential verification failed");
    AppError::Domain {
        code,
        message: sanitize_plugin_error_text(raw_msg, creds),
        retryable: false,
        details: None,
    }
}

pub(super) fn failed_site_item(
    site_id: &str,
    code: impl Into<String>,
    message: impl Into<String>,
    recovery_hint: Option<String>,
    retryable: bool,
) -> WebAccountBrowserImportItemResult {
    WebAccountBrowserImportItemResult {
        site_id: site_id.to_string(),
        status: WebAccountImportItemStatus::Failed,
        account: None,
        error_code: Some(code.into()),
        error_message: Some(message.into()),
        recovery_hint,
        retryable,
    }
}

pub(super) fn recovery_hint_from_details(details: Option<&serde_json::Value>) -> Option<String> {
    details
        .and_then(|d| d.get("recovery_hint"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
}
