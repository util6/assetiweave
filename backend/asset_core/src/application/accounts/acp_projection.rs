//! `acp` 账号 → `agent_engine::AgentAccount` 的纯函数投影契约。
//!
//! 投影只做形状转换与凭据搬运，不读写数据库、不落盘；它存在的意义是证明
//! Spec 2/3 的 Team 切号可以零返工复用统一账号底层。`web` 账号永远投影为 `None`，
//! 两类域的生命周期互不干扰。

use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::agents::account::{AccountProvider, AgentAccount, AuthType};
use crate::backend::domain::{Account, AccountAuthType, AccountCredentialSnapshot, AccountDomain};
use crate::backend::infrastructure::path_utils::expand_path;

pub fn project_acp_account(
    account: &Account,
    credentials: Option<&AccountCredentialSnapshot>,
) -> AppResult<Option<AgentAccount>> {
    if account.domain != AccountDomain::Acp {
        return Ok(None);
    }
    let provider = AccountProvider::parse(&account.provider);
    let (auth_type, credential, custom_config_dir) = match account.auth_type {
        AccountAuthType::ApiKey => (AuthType::ApiKey, Some(require_api_key(credentials)?), None),
        AccountAuthType::OAuthToken => (
            AuthType::OAuthToken,
            Some(require_oauth_token(credentials)?),
            None,
        ),
        AccountAuthType::ConfigDirectory => {
            let stored = account.config_directory_stored_path().ok_or_else(|| {
                AppError::Validation(
                    "config_directory account is missing its config_directory metadata".to_string(),
                )
            })?;
            let resolved = expand_path(&stored)?;
            (
                AuthType::ConfigDirectory,
                None,
                Some(resolved.to_string_lossy().to_string()),
            )
        }
        AccountAuthType::None => (AuthType::None, None, None),
        AccountAuthType::BrowserProfile
        | AccountAuthType::CookieJar
        | AccountAuthType::CompanionBridge => {
            return Err(AppError::Validation(format!(
                "auth type `{}` cannot be projected into an agent account",
                account.auth_type.as_str()
            )));
        }
    };
    Ok(Some(AgentAccount {
        id: account.id.clone(),
        name: account.display_name.clone(),
        provider,
        auth_type,
        credential,
        custom_config_dir,
        env_overrides: credentials
            .map(|snapshot| snapshot.env_overrides.clone().into_iter().collect())
            .unwrap_or_default(),
    }))
}

fn require_api_key(credentials: Option<&AccountCredentialSnapshot>) -> AppResult<String> {
    credentials
        .and_then(|snapshot| snapshot.api_key.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            AppError::Validation(
                "agent account projection requires an api_key credential".to_string(),
            )
        })
}

fn require_oauth_token(credentials: Option<&AccountCredentialSnapshot>) -> AppResult<String> {
    credentials
        .and_then(|snapshot| snapshot.oauth.as_ref())
        .map(|oauth| oauth.access_token.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            AppError::Validation(
                "agent account projection requires an oauth access token".to_string(),
            )
        })
}

#[cfg(test)]
#[path = "acp_projection_tests.rs"]
mod tests;
