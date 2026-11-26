//! 存量网页对话来源的无痛纳管（#260）。
//!
//! 升级前用户只配置了「网页对话来源」而没有账号概念。启动收敛阶段扫描具有
//! `web_records` 能力的来源，为尚未绑定的来源幂等补建初始 `web` 账号槽位：
//!
//! - 账号 ID 由来源 ID 派生的稳定哈希决定，重复启动零新增；
//! - 完全不触碰 `web_record_sessions` / turns / parts，历史记录零丢失、零重复；
//! - 检测到旧版 `requests/auth-probe.json` 探测凭据时迁入受限权限凭据库，
//!   账号状态保持 `needs_reauth`，等待用户或 Spec 2 运行时验证；
//! - 已被用户停用的来源不再自动纳管（解绑语义：停用即退出账号体系）。

use crate::backend::application::conversations::conversation_sync_support::is_web_record_adapter;
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{
    provider_for_site_id, Account, AccountAuthType, AccountCredentialSnapshot, AccountDomain,
    AccountStatus, ConversationSource, CredentialCookie, CredentialCookieJar, WebSyncAccountConfig,
    DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
};
use crate::backend::infrastructure::path_utils::{expand_path, normalize_std_path_for_storage};
use crate::backend::store::{
    begin_immediate, insert_account_sqlx_tx, insert_web_sync_config_sqlx_tx,
    list_web_sync_configs_sqlx, load_account_sqlx,
};
use chrono::Utc;
use std::collections::HashSet;

impl AppService {
    /// 幂等纳管存量网页来源，返回本次新建的账号数量。
    pub async fn adopt_legacy_web_sources(&self) -> AppResult<usize> {
        let pool = self.db.pool();
        let tenant_id = self.tenant_id().to_string();
        let adapters =
            crate::backend::application::conversations::conversation_storage::list_adapters(
                pool, &tenant_id,
            )
            .await?;
        let sources =
            crate::backend::application::conversations::conversation_sources::list_sources(
                pool, &tenant_id,
            )
            .await?;
        let bound: HashSet<String> = list_web_sync_configs_sqlx(pool, &tenant_id)
            .await
            .map_err(AppError::Store)?
            .into_iter()
            .map(|config| config.source_id)
            .collect();

        let mut adopted = 0usize;
        for source in sources {
            // 已停用的来源不纳管：解绑账号正是「删除账号 + 停用来源」，
            // 若把停用来源也纳管，用户删掉的账号会在下次启动复活。
            if !source.enabled || bound.contains(&source.id) {
                continue;
            }
            let adapter = adapters
                .iter()
                .find(|adapter| adapter.id == source.adapter_id);
            if !is_web_record_adapter(adapter, &source.adapter_id) {
                continue;
            }
            let account = build_legacy_account(&source);
            if load_account_sqlx(pool, &tenant_id, &account.id)
                .await
                .map_err(AppError::Store)?
                .is_some()
            {
                continue;
            }
            let config = self.build_legacy_web_config(&account, &source)?;
            self.persist_legacy_account(&account, &config, &source)
                .await?;
            adopted += 1;
        }
        if adopted > 0 {
            tracing::info!(
                action = "account.legacy_adoption.completed",
                tenant_id = %tenant_id,
                adopted,
                "adopted legacy web conversation sources into the unified account model"
            );
        }
        Ok(adopted)
    }

    fn build_legacy_web_config(
        &self,
        account: &Account,
        source: &ConversationSource,
    ) -> AppResult<WebSyncAccountConfig> {
        Ok(WebSyncAccountConfig {
            account_id: account.id.clone(),
            site_id: source.adapter_id.clone(),
            browser_engine: None,
            browser_binary_stored_path: None,
            profile_stored_path: normalize_std_path_for_storage(
                &self.runtime.config().web_profiles_root.join(&account.id),
            )?,
            source_id: source.id.clone(),
            keep_alive_enabled: false,
            keep_alive_interval_hours: DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
            last_synced_at: source.last_synced_at.clone(),
        })
    }

    async fn persist_legacy_account(
        &self,
        account: &Account,
        config: &WebSyncAccountConfig,
        source: &ConversationSource,
    ) -> AppResult<()> {
        let snapshot = self.read_legacy_probe_credentials(source);
        let credential_store = self.account_credential_store();
        if let Some(snapshot) = &snapshot {
            credential_store
                .write(&account.id, snapshot)
                .map_err(AppError::Infra)?;
        }
        let result = async {
            let mut tx = begin_immediate(self.db.pool())
                .await
                .map_err(AppError::Store)?;
            insert_account_sqlx_tx(&mut tx, self.tenant_id(), account)
                .await
                .map_err(AppError::Store)?;
            insert_web_sync_config_sqlx_tx(&mut tx, self.tenant_id(), config)
                .await
                .map_err(AppError::Store)?;
            tx.commit().await.map_err(AppError::Db)?;
            Ok::<(), AppError>(())
        }
        .await;
        if result.is_err() && snapshot.is_some() {
            let _ = credential_store.delete(&account.id);
        }
        result
    }

    /// 把旧版 `requests/auth-probe.json` 的 Cookie 头导入统一凭据信封。
    fn read_legacy_probe_credentials(
        &self,
        source: &ConversationSource,
    ) -> Option<AccountCredentialSnapshot> {
        if source.location.contains("://") {
            return None;
        }
        let root = expand_path(&source.location).ok()?;
        let probe = root.join("requests").join("auth-probe.json");
        let raw = std::fs::read_to_string(probe).ok()?;
        parse_legacy_probe(&raw)
    }
}

fn build_legacy_account(source: &ConversationSource) -> Account {
    let now = Utc::now().to_rfc3339();
    Account {
        id: legacy_account_id(&source.id),
        domain: AccountDomain::Web,
        provider: provider_for_site_id(&source.adapter_id),
        auth_type: AccountAuthType::CookieJar,
        display_name: source.name.clone(),
        account_identifier: None,
        avatar_url: None,
        // 旧凭据可能已过期或缺失，纳管后一律等待验证，绝不臆造 `active`。
        status: AccountStatus::NeedsReauth,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: Some(serde_json::json!({ "adopted_from_source_id": source.id }).to_string()),
        created_at: now.clone(),
        updated_at: now,
    }
}

/// 稳定的存量账号 ID：同一来源无论迁移多少次都得到同一 ID（幂等基石）。
fn legacy_account_id(source_id: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(source_id.as_bytes());
    let hex: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("legacy-web-{hex}")
}

fn parse_legacy_probe(raw: &str) -> Option<AccountCredentialSnapshot> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let headers = value.get("headers")?.as_object()?;
    let header = |name: &str| {
        headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    };
    let cookies = header("Cookie")
        .map(|raw| {
            raw.split(';')
                .filter_map(|pair| {
                    let (name, value) = pair.trim().split_once('=')?;
                    if name.trim().is_empty() || value.trim().is_empty() {
                        return None;
                    }
                    Some(CredentialCookie {
                        name: name.trim().to_string(),
                        value: value.trim().to_string(),
                        domain: String::new(),
                        path: None,
                        expires_at: None,
                        http_only: false,
                        secure: false,
                        same_site: None,
                    })
                })
                .collect::<Vec<_>>()
        })
        .filter(|cookies: &Vec<CredentialCookie>| !cookies.is_empty())?;
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.user_agent = header("User-Agent");
    snapshot.cookie_jar = Some(CredentialCookieJar { cookies });
    Some(snapshot)
}

#[cfg(test)]
#[path = "legacy_adoption_tests.rs"]
mod tests;
