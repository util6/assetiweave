//! 网页账号与对话来源的 1:1 绑定。
//!
//! 每个 `web` 账号独占一个对话来源：来源目录指向账号专属工作区，账号解绑默认
//! 只停用来源并清理凭据，显式清理时才删除历史网页记录与隔离 Profile 目录。

use super::params::WebAccountCreateParams;
use crate::backend::application::{AppError, AppResult, AppService};
use crate::backend::domain::{
    Account, ConversationSourceKind, ConversationStream, WebSyncAccountConfig,
    DEFAULT_KEEP_ALIVE_INTERVAL_HOURS,
};
use crate::backend::infrastructure::path_utils::{
    expand_path, normalize_path_for_storage, normalize_std_path_for_storage,
};

pub(crate) struct WebBindingPlan {
    pub source: ConversationStream,
    /// 来源是否由本次创建（决定事务内是否写入来源行）。
    pub source_is_new: bool,
    pub config: WebSyncAccountConfig,
}

impl AppService {
    pub(crate) async fn plan_web_binding(
        &self,
        account: &Account,
        params: &WebAccountCreateParams,
    ) -> AppResult<WebBindingPlan> {
        let site_id = params.site_id.trim().to_string();
        if site_id.is_empty() {
            return Err(AppError::Validation(
                "web account requires a non-empty site_id".to_string(),
            ));
        }
        let keep_alive_interval_hours = params
            .keep_alive_interval_hours
            .unwrap_or(DEFAULT_KEEP_ALIVE_INTERVAL_HOURS);
        if !(1..=720).contains(&keep_alive_interval_hours) {
            return Err(AppError::Validation(
                "keep_alive_interval_hours must be between 1 and 720".to_string(),
            ));
        }

        let pool = self.db.pool();
        let tenant_id = self.tenant_id();
        if crate::backend::application::conversations::conversation_storage::load_adapter(
            pool, tenant_id, &site_id,
        )
        .await?
        .is_none()
        {
            return Err(AppError::NotFound(format!(
                "conversation adapter not found: {site_id}"
            )));
        }

        let now = chrono::Utc::now().to_rfc3339();
        let profile_stored_path = normalize_std_path_for_storage(
            &self
                .runtime
                .config()
                .isolated_state_root()
                .join("web-profiles")
                .join(&account.id),
        )?;
        let browser_binary_stored_path = match params.browser_binary_path.as_deref() {
            Some(raw) if !raw.trim().is_empty() => Some(normalize_path_for_storage(raw.trim())?),
            _ => None,
        };

        let (source, source_is_new) = match params.source_id.as_deref() {
            Some(source_id) if !source_id.trim().is_empty() => {
                let source_id = source_id.trim();
                let source =
                    crate::backend::application::conversations::conversation_streams::load_source(
                        pool, tenant_id, source_id,
                    )
                    .await?
                    .ok_or_else(|| {
                        AppError::NotFound(format!("conversation source not found: {source_id}"))
                    })?;
                if source.adapter_id != site_id {
                    return Err(AppError::Validation(format!(
                        "conversation source `{}` belongs to adapter `{}`, not `{}`",
                        source.id, source.adapter_id, site_id
                    )));
                }
                let bound = crate::backend::store::find_web_sync_config_by_source_sqlx(
                    pool, tenant_id, source_id,
                )
                .await?;
                if bound.is_some() {
                    return Err(AppError::Conflict(format!(
                        "conversation source already bound to an account: {source_id}"
                    )));
                }
                (source, false)
            }
            _ => {
                let location = match params.source_location.as_deref() {
                    Some(raw) if !raw.trim().is_empty() => normalize_path_for_storage(raw.trim())?,
                    _ => normalize_std_path_for_storage(
                        &self
                            .runtime
                            .config()
                            .web_sources_root()
                            .join(&site_id)
                            .join(&account.id),
                    )?,
                };
                let source = ConversationStream {
                    id: format!("{site_id}-{}", account.id),
                    adapter_id: site_id.clone(),
                    name: params
                        .source_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("{} · {}", account.display_name, site_id)),
                    kind: ConversationSourceKind::Directory,
                    location,
                    config_json: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                };
                (source, true)
            }
        };

        let config = WebSyncAccountConfig {
            account_id: account.id.clone(),
            site_id,
            browser_engine: params.browser_engine,
            browser_binary_stored_path,
            profile_stored_path,
            source_id: source.id.clone(),
            keep_alive_enabled: params.keep_alive_enabled,
            keep_alive_interval_hours,
            last_synced_at: None,
        };
        Ok(WebBindingPlan {
            source,
            source_is_new,
            config,
        })
    }

    /// 删除账号隔离 Profile 目录。
    ///
    /// 只允许删除落在 `web_profiles_root` 之下的目录：`profile_stored_path` 允许被
    /// 手工改成任意锚点，清理逻辑必须自我保护，绝不能把用户目录当 Profile 删掉。
    pub(crate) fn remove_web_profile_directory(&self, account_id: &str, stored_path: &str) -> bool {
        let Ok(stored_root) = normalize_std_path_for_storage(
            &self
                .runtime
                .config()
                .isolated_state_root()
                .join("web-profiles"),
        ) else {
            return false;
        };
        let Ok(root) = expand_path(&stored_root) else {
            return false;
        };
        let Ok(resolved) = expand_path(stored_path) else {
            return false;
        };
        // `expand_path` 只做锚点拼接，不会折叠 `..`；必须先做词法归一化再比较前缀，
        // 否则 `~/web-profiles/<id>/../../../Documents` 会绕过根目录约束。
        let root = lexical_normalize(&root);
        let resolved = lexical_normalize(&resolved);
        let inside_root = resolved.starts_with(&root) && resolved != root;
        if !inside_root || !resolved.is_dir() {
            if resolved.exists() {
                tracing::warn!(
                    action = "account.profile.remove_skipped",
                    account_id = %account_id,
                    path = %resolved.display(),
                    "refused to remove a profile directory outside the managed root"
                );
            }
            return false;
        }
        // 词法检查之后再按真实路径复核一次，堵住符号链接逃逸。
        let (Ok(canon_root), Ok(canon_resolved)) = (root.canonicalize(), resolved.canonicalize())
        else {
            return false;
        };
        if !canon_resolved.starts_with(&canon_root) || canon_resolved == canon_root {
            tracing::warn!(
                action = "account.profile.remove_skipped",
                account_id = %account_id,
                path = %canon_resolved.display(),
                "refused to remove a profile directory that resolves outside the managed root"
            );
            return false;
        }
        match std::fs::remove_dir_all(&canon_resolved) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(
                    action = "account.profile.remove_failed",
                    account_id = %account_id,
                    error = %error,
                    "failed to remove the account profile directory"
                );
                false
            }
        }
    }
}

/// 折叠 `.` / `..` 的词法归一化，不触碰文件系统（ADR-0020 读取侧辅助）。
fn lexical_normalize(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut normalized = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}
