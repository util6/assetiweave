use asset_core::application::accounts::dto::{AccountVerifyResult, AccountView};
use asset_core::domain::{AccountAuthType, AccountDomain, AccountStatus};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountListItemViewModel {
    pub id: String,
    pub domain: AccountDomain,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
    pub auth_type: AccountAuthType,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_identifier: Option<String>,
    pub status: AccountStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_verified_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error_message: Option<String>,
}

impl AccountListItemViewModel {
    pub fn from_view(view: &AccountView) -> Self {
        let account = &view.account;
        let web = view.web_sync.as_ref();
        Self {
            id: account.id.clone(),
            domain: account.domain,
            provider: account.provider.clone(),
            site_id: web.map(|config| config.site_id.clone()),
            auth_type: account.auth_type,
            display_name: account.display_name.clone(),
            account_identifier: account.account_identifier.clone(),
            status: account.status,
            last_verified_at: account.last_verified_at.clone(),
            expires_at: account.expires_at.clone(),
            source_id: web.map(|config| config.source_id.clone()),
            last_synced_at: web.and_then(|config| config.last_synced_at.clone()),
            last_error_code: account.last_error_code.clone(),
            last_error_message: account.last_error_message.clone(),
        }
    }

    pub fn platform_label(&self) -> String {
        match &self.site_id {
            Some(site_id) if site_id != &self.provider => {
                format!("{} ({site_id})", self.provider)
            }
            Some(site_id) => site_id.clone(),
            None => self.provider.clone(),
        }
    }

    pub fn identity_label(&self) -> String {
        match self.account_identifier.as_deref() {
            Some(identifier) if !identifier.is_empty() && identifier != self.display_name => {
                format!("{} ({identifier})", self.display_name)
            }
            Some(identifier) if !identifier.is_empty() => identifier.to_string(),
            _ => self.display_name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountVerifyViewModel {
    pub account_id: String,
    pub domain: AccountDomain,
    pub provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site_id: Option<String>,
    pub auth_type: AccountAuthType,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_identifier: Option<String>,
    pub status: AccountStatus,
    pub verified: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_verified_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl AccountVerifyViewModel {
    pub fn from_parts(view: &AccountView, result: &AccountVerifyResult) -> Self {
        let account = &view.account;
        Self {
            account_id: result.account_id.clone(),
            domain: account.domain,
            provider: account.provider.clone(),
            site_id: view.web_sync.as_ref().map(|config| config.site_id.clone()),
            auth_type: account.auth_type,
            display_name: account.display_name.clone(),
            account_identifier: account.account_identifier.clone(),
            status: result.status,
            verified: result.verified,
            last_verified_at: account.last_verified_at.clone(),
            expires_at: account.expires_at.clone(),
            error_code: result.error_code.clone(),
            message: result.message.clone(),
        }
    }

    pub fn is_healthy(&self) -> bool {
        self.verified && matches!(self.status, AccountStatus::Active | AccountStatus::Expiring)
    }

    pub fn platform_label(&self) -> String {
        match &self.site_id {
            Some(site_id) if site_id != &self.provider => {
                format!("{} ({site_id})", self.provider)
            }
            Some(site_id) => site_id.clone(),
            None => self.provider.clone(),
        }
    }
}

pub fn format_account_timestamp(time_str: Option<&str>) -> String {
    let Some(ts) = time_str.map(str::trim).filter(|s| !s.is_empty()) else {
        return "Never".to_string();
    };
    chrono::DateTime::parse_from_rfc3339(ts)
        .map(|dt| {
            dt.with_timezone(&chrono::Utc)
                .format("%Y-%m-%d %H:%M:%S UTC")
                .to_string()
        })
        .unwrap_or_else(|_| ts.to_string())
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
