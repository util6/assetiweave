//! 统一账号中心领域模型（#256 Spec 1 / #260）。
//!
//! 账号是跨业务域的一等实体：`domain` 区分 `web`（网页记录同步）与 `acp`
//! （Team / Agent 执行账号）等生命周期，同一提供方可以同时存在两类账号而互不干扰。
//!
//! 本模块只承载纯数据、枚举与不变量判断，不触碰 I/O、环境变量与存储层。

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 网页同步保活的默认间隔（小时）。
pub const DEFAULT_KEEP_ALIVE_INTERVAL_HOURS: i64 = 24;

/// 凭据快照信封的当前版本。
pub const ACCOUNT_CREDENTIAL_SCHEMA_VERSION: u32 = 1;

/// 业务域：账号归属的生命周期边界。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountDomain {
    /// 网页记录同步账号（浏览器 Profile / Cookie Jar）。
    Web,
    /// ACP（Team / Agent 执行）账号。
    Acp,
}

impl AccountDomain {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Acp => "acp",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "web" => Some(Self::Web),
            "acp" => Some(Self::Acp),
            _ => None,
        }
    }

    pub const fn requires_web_sync_config(self) -> bool {
        matches!(self, Self::Web)
    }
}

/// 认证形态。`oauth_token` 为 OAuth 2.0 预留槽位（Spec 1 不实现授权流程）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountAuthType {
    BrowserProfile,
    CookieJar,
    /// 本地网页桥接（#410）：账号由伴侣浏览器扩展经 `127.0.0.1` 桥接喂数据，
    /// 零磁盘凭据落盘，也不存在浏览器 Profile / Cookie Jar。
    CompanionBridge,
    // 显式 rename：`rename_all = "snake_case"` 会把 `OAuthToken` 拆成 `o_auth_token`，
    // 与 `as_str()`/数据库落盘/前端 TS 的 `oauth_token` 分叉。这里锁定为 `oauth_token`。
    #[serde(rename = "oauth_token")]
    OAuthToken,
    ApiKey,
    ConfigDirectory,
    None,
}

impl AccountAuthType {
    /// 全部取值。新增 variant 时同步补齐，`as_str`/`parse` 的穷尽 `match` 亦会强制更新。
    pub const ALL: &'static [Self] = &[
        Self::BrowserProfile,
        Self::CookieJar,
        Self::CompanionBridge,
        Self::OAuthToken,
        Self::ApiKey,
        Self::ConfigDirectory,
        Self::None,
    ];

    /// 该认证形态是否完全不落盘任何凭据文件。
    pub const fn is_credential_free(self) -> bool {
        matches!(self, Self::CompanionBridge)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BrowserProfile => "browser_profile",
            Self::CookieJar => "cookie_jar",
            Self::CompanionBridge => "companion_bridge",
            Self::OAuthToken => "oauth_token",
            Self::ApiKey => "api_key",
            Self::ConfigDirectory => "config_directory",
            Self::None => "none",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "browser_profile" => Some(Self::BrowserProfile),
            "cookie_jar" => Some(Self::CookieJar),
            "companion_bridge" => Some(Self::CompanionBridge),
            "oauth_token" => Some(Self::OAuthToken),
            "api_key" => Some(Self::ApiKey),
            "config_directory" => Some(Self::ConfigDirectory),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

/// 网页账号锁定创建 Profile 时使用的浏览器内核。
///
/// 锁定是刻意的：切换系统默认浏览器会让既有的 Cookie 解密上下文失效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WebBrowserEngine {
    Chrome,
    Edge,
}

impl WebBrowserEngine {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "chrome" => Some(Self::Chrome),
            "edge" => Some(Self::Edge),
            _ => None,
        }
    }
}

/// 统一账号健康状态机。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    Active,
    Expiring,
    NeedsReauth,
    Disabled,
    Error,
}

impl AccountStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Expiring => "expiring",
            Self::NeedsReauth => "needs_reauth",
            Self::Disabled => "disabled",
            Self::Error => "error",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "active" => Some(Self::Active),
            "expiring" => Some(Self::Expiring),
            "needs_reauth" => Some(Self::NeedsReauth),
            "disabled" => Some(Self::Disabled),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// 统一账号主记录（不含 `tenant_id`：租户边界由仓储层强制）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Account {
    pub id: String,
    pub domain: AccountDomain,
    pub provider: String,
    pub auth_type: AccountAuthType,
    pub display_name: String,
    pub account_identifier: Option<String>,
    pub avatar_url: Option<String>,
    pub status: AccountStatus,
    pub last_verified_at: Option<String>,
    pub expires_at: Option<String>,
    pub last_error_code: Option<String>,
    pub last_error_message: Option<String>,
    pub metadata_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl Account {
    pub fn is_web(&self) -> bool {
        self.domain.requires_web_sync_config()
    }

    /// `acp` 账号的可选配置目录（便携锚点形态），从 `metadata_json.config_directory` 读取。
    ///
    /// 选择 metadata 而非独立列，是为了让 `acp` 的差异化字段不反向污染主表；
    /// 读取方必须自行 `expand_path` 后再做 I/O（ADR-0020）。
    pub fn config_directory_stored_path(&self) -> Option<String> {
        let raw = self.metadata_json.as_deref()?;
        let value: serde_json::Value = serde_json::from_str(raw).ok()?;
        value
            .get("config_directory")
            .or_else(|| value.get("config_dir"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    }
}

/// 网页同步账号扩展配置，与 [`Account`] 1:1。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WebSyncAccountConfig {
    pub account_id: String,
    /// 站点标识，如 `chatgpt-web` / `gemini-web` / `qwen-web` / `doubao-web`，同时也是网页适配器 ID。
    pub site_id: String,
    pub browser_engine: Option<WebBrowserEngine>,
    /// 锁定浏览器二进制路径（便携锚点形态）。
    pub browser_binary_stored_path: Option<String>,
    /// 账号隔离 Profile 目录（便携锚点形态），I/O 前展开。
    pub profile_stored_path: String,
    /// 1:1 绑定的对话来源 ID。
    pub source_id: String,
    pub keep_alive_enabled: bool,
    pub keep_alive_interval_hours: i64,
    pub last_synced_at: Option<String>,
}

/// 账号列表过滤条件。`None` 表示不限制。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountListFilter {
    pub domain: Option<AccountDomain>,
    pub provider: Option<String>,
    pub site_id: Option<String>,
    pub status: Option<AccountStatus>,
}

/// 版本化凭据快照信封：统一承载网页 Cookie Jar / UA / 扩展令牌与未来 ACP 凭据。
///
/// 该结构只经由 `0600` 凭据文件读写，禁止进入日志、事件或任何 DTO。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccountCredentialSnapshot {
    pub version: u32,
    pub auth_type: AccountAuthType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie_jar: Option<CredentialCookieJar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    /// 站点扩展字段（如 accessToken、自定义 header）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oauth: Option<OAuthCredential>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env_overrides: BTreeMap<String, String>,
}

impl AccountCredentialSnapshot {
    pub fn new(auth_type: AccountAuthType) -> Self {
        Self {
            version: ACCOUNT_CREDENTIAL_SCHEMA_VERSION,
            auth_type,
            cookie_jar: None,
            user_agent: None,
            extension: None,
            oauth: None,
            api_key: None,
            env_overrides: BTreeMap::new(),
        }
    }

    pub fn supports_auth_type(&self, auth_type: AccountAuthType) -> bool {
        self.auth_type == auth_type
    }

    /// 网页会话凭据是否成型：Cookie Jar 非空，或至少带有一枚扩展令牌。
    pub fn has_browser_session(&self) -> bool {
        self.cookie_jar
            .as_ref()
            .is_some_and(|jar| !jar.cookies.is_empty())
            || self
                .extension
                .as_ref()
                .is_some_and(|value| !value.is_null())
    }

    /// 凭据是否足以支撑一次真实调用（首期验证入口只做完整性判定）。
    pub fn is_complete(&self) -> bool {
        match self.auth_type {
            AccountAuthType::BrowserProfile | AccountAuthType::CookieJar => {
                self.has_browser_session()
            }
            // 桥接账号不落盘任何凭据，完整性恒成立。
            AccountAuthType::CompanionBridge => true,
            AccountAuthType::OAuthToken => self
                .oauth
                .as_ref()
                .is_some_and(|oauth| !oauth.access_token.trim().is_empty()),
            AccountAuthType::ApiKey => self
                .api_key
                .as_deref()
                .is_some_and(|key| !key.trim().is_empty()),
            AccountAuthType::ConfigDirectory => true,
            AccountAuthType::None => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CredentialCookieJar {
    #[serde(default)]
    pub cookies: Vec<CredentialCookie>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CredentialCookie {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub http_only: bool,
    #[serde(default)]
    pub secure: bool,
    #[serde(default, alias = "sameSite", skip_serializing_if = "Option::is_none")]
    pub same_site: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OAuthCredential {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
}

/// 由站点标识推断提供方；未知站点回退为站点标识本身（允许自定义提供方）。
pub fn provider_for_site_id(site_id: &str) -> String {
    let lower = site_id.to_ascii_lowercase();
    let known = [
        ("chatgpt", "openai"),
        ("openai", "openai"),
        ("gemini", "google"),
        ("bard", "google"),
        ("claude", "claude"),
        ("qwen", "qwen"),
        ("doubao", "doubao"),
        ("codex", "codex"),
        ("antigravity", "antigravity"),
    ];
    for (needle, provider) in known {
        if lower.contains(needle) {
            return provider.to_string();
        }
    }
    site_id.to_string()
}

#[cfg(test)]
#[path = "domain_tests.rs"]
mod tests;
