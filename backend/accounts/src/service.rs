//! `AccountsService` 统一账号管理服务（ADR-0029 纵切切片）。
//!
//! 负责编排账号事务、凭据副作用与来源绑定；SQL 统一收口于 `store.rs`，
//! 凭据文件受限权限读写统一收口于 `credentials.rs`。

use crate::credentials::AccountCredentialStore;
use crate::domain::{
    Account, AccountAuthType, AccountCredentialSnapshot, AccountDomain, AccountStatus,
    WebSyncAccountConfig,
};
use crate::dto::{AccountDeleteResult, AccountVerifyResult, AccountView};
use crate::params::{
    clean_optional, AccountCreateParams, AccountDeleteParams, AccountHealthUpdateParams,
    AccountListParams, AccountSetEnabledParams, AccountUpdateParams, AccountVerifyParams,
};
use crate::store::{
    delete_account_tx, insert_account_tx, insert_web_sync_config_tx, list_accounts_sqlx,
    list_web_sync_configs_sqlx, load_account_sqlx, load_web_sync_config_sqlx, update_account_tx,
};
use agent_engine::domain::account::AgentAccount;
use asset_core::contracts::account_ports::AccountConversationBindingPort;
use asset_core::contracts::StateDomain;
use asset_core::contracts::{AppError, AppResult};
use asset_core::db::{begin_immediate, bump_state_revision_sqlx};
use asset_core::host::path_utils::expand_path;
use asset_core::runtime::KernelRuntime;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Clone)]
pub struct AccountsService {
    pub(crate) kernel: Arc<KernelRuntime>,
    pub(crate) conversation_binding: Arc<dyn AccountConversationBindingPort>,
}

impl AccountsService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        conversation_binding: Arc<dyn AccountConversationBindingPort>,
    ) -> Self {
        Self {
            kernel,
            conversation_binding,
        }
    }

    /// 账号凭据存储。根目录由运行时配置决定，测试/临时实例自动落到隔离目录。
    pub fn account_credential_store(&self) -> AccountCredentialStore {
        AccountCredentialStore::new(self.kernel.config().credentials_root.clone())
    }

    pub async fn list_accounts(&self, params: AccountListParams) -> AppResult<Vec<AccountView>> {
        let pool = self.kernel.pool();
        let accounts = list_accounts_sqlx(pool, &params.into_filter())
            .await
            .map_err(AppError::Store)?;
        let mut configs: HashMap<String, WebSyncAccountConfig> = list_web_sync_configs_sqlx(pool)
            .await
            .map_err(AppError::Store)?
            .into_iter()
            .map(|config| (config.account_id.clone(), config))
            .collect();
        let synced_session_counts = self
            .conversation_binding
            .count_web_sessions_by_source()
            .await?;
        Ok(accounts
            .into_iter()
            .map(|account| {
                let web_sync = configs.remove(&account.id);
                let synced_session_count = web_sync
                    .as_ref()
                    .and_then(|config| synced_session_counts.get(&config.source_id).copied());
                AccountView::new(account, web_sync).with_synced_session_count(synced_session_count)
            })
            .collect())
    }

    pub async fn get_account(&self, account_id: &str) -> AppResult<AccountView> {
        let account = self.require_account(account_id).await?;
        let web_sync = self.load_web_sync_optional(&account).await?;
        self.view_with_synced_count(account, web_sync).await
    }

    pub async fn create_account(&self, params: AccountCreateParams) -> AppResult<AccountView> {
        let provider = require_text(&params.provider, "provider")?;
        let display_name = require_text(&params.display_name, "display_name")?;
        validate_auth_type_for_domain(params.domain, params.auth_type)?;
        if let Some(credentials) = &params.credentials {
            if !credentials.supports_auth_type(params.auth_type) {
                return Err(AppError::Validation(format!(
                    "credential snapshot auth type `{}` does not match account auth type `{}`",
                    credentials.auth_type.as_str(),
                    params.auth_type.as_str()
                )));
            }
        }
        let web_params = match params.domain {
            AccountDomain::Web => Some(params.web.as_ref().ok_or_else(|| {
                AppError::Validation(
                    "web accounts require web site and profile configuration".to_string(),
                )
            })?),
            AccountDomain::Acp => {
                if params.web.is_some() {
                    return Err(AppError::Validation(
                        "acp accounts must not carry web sync configuration".to_string(),
                    ));
                }
                None
            }
        };

        let now = Utc::now().to_rfc3339();
        let account = Account {
            id: Uuid::new_v4().to_string(),
            domain: params.domain,
            provider,
            auth_type: params.auth_type,
            display_name,
            account_identifier: clean_optional(params.account_identifier),
            avatar_url: clean_optional(params.avatar_url),
            status: AccountStatus::Active,
            last_verified_at: None,
            expires_at: None,
            last_error_code: None,
            last_error_message: None,
            metadata_json: clean_optional(params.metadata_json),
            created_at: now.clone(),
            updated_at: now,
        };
        let plan = match web_params {
            Some(web_params) => Some(self.plan_web_binding(&account, web_params).await?),
            None => None,
        };

        // 先写凭据再提交账号：失败路径删掉孤儿凭据文件。反序（先提交后写凭据）
        // 会让接口返回错误却已经留下一个没有凭据的账号，对调用方更不可恢复。
        let credential_store = self.account_credential_store();
        if let Some(credentials) = &params.credentials {
            credential_store
                .write(&account.id, credentials)
                .map_err(AppError::Infra)?;
        }

        let written = async {
            let mut tx = begin_immediate(self.kernel.pool())
                .await
                .map_err(AppError::Store)?;
            insert_account_tx(&mut tx, &account)
                .await
                .map_err(AppError::Store)?;
            if let Some(plan) = &plan {
                if let Some(stream) = &plan.new_stream {
                    self.conversation_binding
                        .upsert_stream_tx(&mut tx, stream)
                        .await?;
                }
                insert_web_sync_config_tx(&mut tx, &plan.config)
                    .await
                    .map_err(AppError::Store)?;
            }
            bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
                .await
                .map_err(AppError::Store)?;
            tx.commit().await.map_err(AppError::Db)?;
            Ok::<(), AppError>(())
        }
        .await;

        if let Err(error) = written {
            if params.credentials.is_some() {
                let _ = credential_store.delete(&account.id);
            }
            return Err(error);
        }

        Ok(AccountView::new(account, plan.map(|plan| plan.config)))
    }

    pub async fn update_account(&self, params: AccountUpdateParams) -> AppResult<AccountView> {
        let mut account = self.require_account(&params.account_id).await?;
        if let Some(display_name) = params.display_name.as_deref() {
            account.display_name = require_text(display_name, "display_name")?;
        }
        if params.account_identifier.is_some() {
            account.account_identifier = clean_optional(params.account_identifier);
        }
        if params.avatar_url.is_some() {
            account.avatar_url = clean_optional(params.avatar_url);
        }
        if params.metadata_json.is_some() {
            account.metadata_json = clean_optional(params.metadata_json);
        }
        account.updated_at = Utc::now().to_rfc3339();
        let mut tx = begin_immediate(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        update_account_tx(&mut tx, &account)
            .await
            .map_err(AppError::Store)?;
        bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        self.get_account(&account.id).await
    }

    /// 启停账号：仅更新 `accounts.status`（ADR-0025 执行条件为「插件已声明启用 && 账号 Active」）。
    pub async fn set_account_enabled(
        &self,
        params: AccountSetEnabledParams,
    ) -> AppResult<AccountView> {
        let mut account = self.require_account(&params.account_id).await?;
        let now = Utc::now().to_rfc3339();
        account.status = if params.enabled {
            AccountStatus::Active
        } else {
            AccountStatus::Disabled
        };
        account.last_error_code = None;
        account.last_error_message = None;
        account.updated_at = now.clone();

        let web_sync = self.load_web_sync_optional(&account).await?;
        let mut tx = begin_immediate(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        update_account_tx(&mut tx, &account)
            .await
            .map_err(AppError::Store)?;
        bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        self.view_with_synced_count(account, web_sync).await
    }

    pub async fn update_account_health(
        &self,
        params: AccountHealthUpdateParams,
    ) -> AppResult<AccountView> {
        let mut account = self.require_account(&params.account_id).await?;
        account.status = params.status;
        account.last_verified_at = params.last_verified_at;
        account.expires_at = params.expires_at;
        account.last_error_code = params.last_error_code;
        account.last_error_message = params.last_error_message;
        account.updated_at = Utc::now().to_rfc3339();
        let mut tx = begin_immediate(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        update_account_tx(&mut tx, &account)
            .await
            .map_err(AppError::Store)?;
        bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        self.get_account(&account.id).await
    }

    /// 单账号验证：`companion_bridge` 仅检查桥接绑定完整性，其余账号校验凭据与目录可达性。
    pub async fn verify_account(
        &self,
        params: AccountVerifyParams,
    ) -> AppResult<AccountVerifyResult> {
        self.verify_account_with_context(params).await
    }

    pub(crate) async fn verify_account_with_context(
        &self,
        params: AccountVerifyParams,
    ) -> AppResult<AccountVerifyResult> {
        let account = self.require_account(&params.account_id).await?;
        // #410 / #413：`companion_bridge` 账号零受控浏览器拉起、零凭据文件访问——
        // 健康态只由桥接配置完整性（邮箱标识 + 网页绑定配置）决定。
        if account.auth_type.is_credential_free() {
            return self.verify_companion_bridge_account(account).await;
        }
        let credentials = self
            .account_credential_store()
            .read(&account.id)
            .map_err(AppError::Infra)?;
        let (assessed_status, error_code, message) =
            assess_account_credentials(&account, credentials.as_ref());
        self.persist_account_verify_outcome(account, assessed_status, error_code, message)
            .await
    }

    async fn persist_account_verify_outcome(
        &self,
        mut account: Account,
        assessed_status: AccountStatus,
        error_code: Option<String>,
        message: Option<String>,
    ) -> AppResult<AccountVerifyResult> {
        // 验证只反映凭据或桥接事实，绝不越权重启用用户手动停用的账号。
        let status = if account.status == AccountStatus::Disabled {
            AccountStatus::Disabled
        } else {
            assessed_status
        };
        let now = Utc::now().to_rfc3339();
        account.status = status;
        account.last_verified_at = Some(now.clone());
        account.last_error_code = error_code.clone();
        account.last_error_message = message.clone();
        account.updated_at = now;
        let mut tx = begin_immediate(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        update_account_tx(&mut tx, &account)
            .await
            .map_err(AppError::Store)?;
        bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
            .await
            .map_err(AppError::Store)?;
        tx.commit().await.map_err(AppError::Db)?;
        Ok(AccountVerifyResult {
            account_id: account.id,
            status,
            verified: error_code.is_none(),
            error_code,
            message,
        })
    }

    /// `companion_bridge` 账号的健康态判定（#410）。
    ///
    /// 零凭据文件读取、零受控浏览器拉起：健康态只由「账号邮箱标识 + 网页绑定配置」
    /// 的完整性决定。用户手动停用的账号绝不越权改回 `Active`。
    async fn verify_companion_bridge_account(
        &self,
        account: Account,
    ) -> AppResult<AccountVerifyResult> {
        let web_sync = self.load_web_sync_optional(&account).await?;
        let has_identifier = account
            .account_identifier
            .as_deref()
            .map(str::trim)
            .is_some_and(|value| !value.is_empty());
        let (assessed, error_code, message) = match (has_identifier, web_sync.as_ref()) {
            (true, Some(_)) => (AccountStatus::Active, None, None),
            (false, _) => (
                AccountStatus::NeedsReauth,
                Some("companion_account_identifier_missing".to_string()),
                Some("companion bridge account has no account identifier".to_string()),
            ),
            (true, None) => (
                AccountStatus::NeedsReauth,
                Some("companion_binding_missing".to_string()),
                Some("companion bridge account has no web sync binding".to_string()),
            ),
        };
        self.persist_account_verify_outcome(account, assessed, error_code, message)
            .await
    }

    /// 解绑/删除账号。
    ///
    /// 默认保留既有网页记录与隔离目录，只停用来源并清理凭据；
    /// `purge_history = true` 时连带删除历史网页记录、来源行与隔离 Profile 目录。
    pub async fn delete_account(
        &self,
        params: AccountDeleteParams,
    ) -> AppResult<AccountDeleteResult> {
        let account = self.require_account(&params.account_id).await?;
        let web_sync = self.load_web_sync_optional(&account).await?;

        let mut tx = begin_immediate(self.kernel.pool())
            .await
            .map_err(AppError::Store)?;
        let mut purged_history = false;
        if let Some(web_sync) = &web_sync {
            if params.purge_history {
                self.conversation_binding
                    .purge_stream_history_tx(&mut tx, &web_sync.source_id)
                    .await?;
                purged_history = true;
            }
        }
        let deleted = delete_account_tx(&mut tx, &account.id)
            .await
            .map_err(AppError::Store)?;
        if purged_history {
            bump_state_revision_sqlx(&mut tx, StateDomain::Conversations)
                .await
                .map_err(AppError::Store)?;
        }
        if deleted {
            bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
                .await
                .map_err(AppError::Store)?;
        }
        tx.commit().await.map_err(AppError::Db)?;

        let removed_credentials = match self.account_credential_store().delete(&account.id) {
            Ok(removed) => removed,
            Err(error) => {
                tracing::warn!(
                    action = "account.credentials.delete_failed",
                    account_id = %account.id,
                    error = %error,
                    "account row deleted but its credential file could not be removed"
                );
                false
            }
        };
        let removed_profile_directory = match (&web_sync, params.purge_history) {
            (Some(web_sync), true) => {
                self.remove_web_profile_directory(&account.id, &web_sync.profile_stored_path)
            }
            _ => false,
        };
        Ok(AccountDeleteResult {
            account_id: account.id,
            purged_history: params.purge_history,
            removed_credentials,
            removed_profile_directory,
        })
    }

    /// 把 `acp` 账号投影为 `agent_engine` 执行账号结构；`web` 账号恒为 `None`。
    ///
    /// 这是 Spec 2/3 Team 切号的数据层契约入口：投影只读账号与凭据，不产生副作用。
    pub async fn project_account_as_agent(
        &self,
        account_id: &str,
    ) -> AppResult<Option<AgentAccount>> {
        let account = self.require_account(account_id).await?;
        if account.domain != AccountDomain::Acp {
            return Ok(None);
        }
        let credentials = self
            .account_credential_store()
            .read(&account.id)
            .map_err(AppError::Infra)?;
        crate::acp_projection::project_acp_account(&account, credentials.as_ref())
    }

    /// 统一构造 `AccountView` 并补齐 `synced_session_count`。
    ///
    /// 单一真相源入口：`get_account` / `set_account_enabled` / `update_account`
    /// （后者转调 `get_account`）都经此，避免某些返回点漏填导致前端会话数短暂消失。
    /// `list_accounts` 走批量聚合查询，语义等同但避免 N+1。
    async fn view_with_synced_count(
        &self,
        account: Account,
        web_sync: Option<WebSyncAccountConfig>,
    ) -> AppResult<AccountView> {
        let synced_session_count = match web_sync.as_ref() {
            Some(config) => self
                .conversation_binding
                .count_web_sessions_by_source()
                .await?
                .get(&config.source_id)
                .copied(),
            None => None,
        };
        Ok(AccountView::new(account, web_sync).with_synced_session_count(synced_session_count))
    }

    /// 网页账号的扩展配置；非 web 账号恒为 `None`。
    pub(super) async fn load_web_sync_optional(
        &self,
        account: &Account,
    ) -> AppResult<Option<WebSyncAccountConfig>> {
        if !account.is_web() {
            return Ok(None);
        }
        load_web_sync_config_sqlx(self.kernel.pool(), &account.id)
            .await
            .map_err(AppError::Store)
    }

    pub(super) async fn require_account(&self, account_id: &str) -> AppResult<Account> {
        load_account_sqlx(self.kernel.pool(), account_id)
            .await
            .map_err(AppError::Store)?
            .ok_or_else(|| AppError::NotFound(format!("account not found: {account_id}")))
    }
}

pub(super) fn validate_auth_type_for_domain(
    domain: AccountDomain,
    auth_type: AccountAuthType,
) -> AppResult<()> {
    let compatible = match domain {
        AccountDomain::Web => matches!(
            auth_type,
            AccountAuthType::BrowserProfile
                | AccountAuthType::CookieJar
                | AccountAuthType::CompanionBridge
        ),
        AccountDomain::Acp => matches!(
            auth_type,
            AccountAuthType::ApiKey
                | AccountAuthType::OAuthToken
                | AccountAuthType::ConfigDirectory
                | AccountAuthType::None
        ),
    };
    if compatible {
        Ok(())
    } else {
        Err(AppError::Validation(format!(
            "auth type `{}` is not supported for the `{}` account domain",
            auth_type.as_str(),
            domain.as_str()
        )))
    }
}

fn assess_account_credentials(
    account: &Account,
    credentials: Option<&AccountCredentialSnapshot>,
) -> (AccountStatus, Option<String>, Option<String>) {
    let Some(credentials) = credentials else {
        return (
            AccountStatus::NeedsReauth,
            Some("credentials_missing".to_string()),
            Some("no credential snapshot is stored for this account".to_string()),
        );
    };
    if !credentials.is_complete() {
        return (
            AccountStatus::NeedsReauth,
            Some("credentials_incomplete".to_string()),
            Some("the stored credential snapshot is incomplete".to_string()),
        );
    }
    if account.auth_type == AccountAuthType::ConfigDirectory {
        let Some(stored) = account.config_directory_stored_path() else {
            return (
                AccountStatus::NeedsReauth,
                Some("config_directory_missing".to_string()),
                Some("config_directory metadata is not set".to_string()),
            );
        };
        let exists = expand_path(&stored)
            .map(|path| path.is_dir())
            .unwrap_or(false);
        if !exists {
            return (
                AccountStatus::NeedsReauth,
                Some("config_directory_missing".to_string()),
                Some("the configured account directory does not exist".to_string()),
            );
        }
    }
    (AccountStatus::Active, None, None)
}

pub(super) fn require_text(value: &str, field: &str) -> AppResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(AppError::Validation(format!("{field} must not be empty")));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
