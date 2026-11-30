use crate::backend::domain::{
    AccountAuthType, AccountCredentialSnapshot, AccountDomain, AccountListFilter, AccountStatus,
    WebBrowserEngine,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// 创建统一账号。
///
/// `web` 业务域必须提供 [`WebAccountCreateParams`]（含站点与隔离 Profile 配置），
/// `acp` 业务域可携带 `api_key` / `oauth_token` / `config_directory` 凭据。
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountCreateParams {
    pub domain: AccountDomain,
    pub provider: String,
    pub auth_type: AccountAuthType,
    pub display_name: String,
    #[serde(default)]
    pub account_identifier: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub metadata_json: Option<String>,
    /// `domain = web` 时必填。
    #[serde(default)]
    pub web: Option<WebAccountCreateParams>,
    /// 凭据快照；只写入 `0600` 凭据文件，绝不回传。
    #[serde(default)]
    pub credentials: Option<AccountCredentialSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebAccountCreateParams {
    /// 站点标识，同时作为网页适配器 ID（如 `chatgpt-web`）。
    pub site_id: String,
    /// 复用既有对话来源；缺省时由 AppService 自动创建 1:1 来源。
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub source_name: Option<String>,
    /// 来源目录；缺省为账号专属工作区（便携锚点落盘）。
    #[serde(default)]
    pub source_location: Option<String>,
    #[serde(default)]
    pub browser_engine: Option<WebBrowserEngine>,
    /// 锁定浏览器二进制路径（便携锚点落盘）。
    #[serde(default)]
    pub browser_binary_path: Option<String>,
    #[serde(default)]
    pub keep_alive_enabled: bool,
    #[serde(default)]
    pub keep_alive_interval_hours: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct AccountListParams {
    #[serde(default)]
    pub domain: Option<AccountDomain>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub site_id: Option<String>,
    #[serde(default)]
    pub status: Option<AccountStatus>,
}

impl AccountListParams {
    pub fn into_filter(self) -> AccountListFilter {
        AccountListFilter {
            domain: self.domain,
            provider: clean_optional(self.provider),
            site_id: clean_optional(self.site_id),
            status: self.status,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountUpdateParams {
    pub account_id: String,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub account_identifier: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountSetEnabledParams {
    pub account_id: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountHealthUpdateParams {
    pub account_id: String,
    pub status: AccountStatus,
    #[serde(default)]
    pub last_verified_at: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub last_error_code: Option<String>,
    #[serde(default)]
    pub last_error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountDeleteParams {
    pub account_id: String,
    /// 默认保留既有网页记录与隔离目录；显式开启时连带清除。
    #[serde(default)]
    pub purge_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AccountVerifyParams {
    pub account_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebAccountLoginParams {
    pub site_id: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub target_url: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub keep_alive_enabled: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct WebAccountsSyncParams {
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub site_id: Option<String>,
    #[serde(default)]
    pub mode: crate::backend::application::ConversationSyncMode,
    #[serde(default)]
    pub allow_interactive: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebAccountKeepaliveParams {
    pub account_id: String,
    pub enabled: bool,
    #[serde(default)]
    pub interval_hours: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ManualCredentialFormatKind {
    Curl,
    #[serde(alias = "cookie")]
    CookieHeader,
    #[serde(alias = "json_cookies")]
    Json,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebAccountBrowserImportParams {
    #[serde(alias = "engine")]
    pub browser_engine: WebBrowserEngine,
    pub profile_id: String,
    #[serde(default)]
    pub site_ids: Vec<String>,
    /// 单站点调用便捷字段；当 `site_ids` 为空或同时传入时自动去重合并。
    #[serde(default)]
    pub site_id: Option<String>,
    #[serde(default)]
    pub keep_alive_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebAccountManualImportParams {
    pub site_id: String,
    pub input: String,
    #[serde(default)]
    pub format: Option<ManualCredentialFormatKind>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub keep_alive_enabled: bool,
}

/// 去空白并把空串折叠为 `None`；账号可选字段的统一清洗规则。
pub(crate) fn clean_optional(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}
