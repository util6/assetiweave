use super::engine::BrowserEngine;

/// Chrome / Edge Profile 读取链路的结构化错误。
///
/// 设计约束：
///
/// - 每个变体都必须携带稳定的 `snake_case` 错误码，供前端与 CLI 精确分派与本地化；
/// - 消息里只允许出现浏览器标识、Profile 标识与目标域名数量一类非敏感信息，
///   **绝不包含 Cookie 名值、请求头或授权凭据**；
/// - 权限拒绝与数据库占用属于可重试/可恢复分支，其余多为配置或输入问题。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BrowserReadError {
    #[error("no Chrome or Edge user data directory exists on this host")]
    BrowserRootsMissing,

    #[error("no Chrome or Edge profile was found on this host")]
    NoBrowserProfilesFound,

    #[error("{engine} user data directory was not found")]
    BrowserRootMissing { engine: BrowserEngine },

    #[error("{engine} Local State metadata could not be read: {reason}")]
    LocalStateUnreadable {
        engine: BrowserEngine,
        reason: String,
    },

    #[error("{engine} Local State metadata is invalid: {reason}")]
    LocalStateInvalid {
        engine: BrowserEngine,
        reason: String,
    },

    #[error("{engine} profile {profile_id} does not exist")]
    ProfileNotFound {
        engine: BrowserEngine,
        profile_id: String,
    },

    #[error("browser profile identifier is invalid")]
    InvalidProfileId,

    #[error("{engine} profile {profile_id} has no readable cookie database")]
    CookieDatabaseMissing {
        engine: BrowserEngine,
        profile_id: String,
    },

    #[error("the browser cookie database could not be read: {reason}")]
    CookieDatabaseUnreadable { reason: String },

    #[error("the operating system denied access to the browser cookie database")]
    PermissionDenied,

    #[error("the browser cookie database is locked by another process")]
    CookieDatabaseLocked,

    #[error("{engine} profile {profile_id} cookies could not be decrypted")]
    DecryptionFailed {
        engine: BrowserEngine,
        profile_id: String,
    },

    #[error("no target domain was provided")]
    NoTargetDomains,

    // 刻意不回显调用方原文：域名参数偶尔会被上游误塞进整段 Cookie 头，
    // 错误消息必须保持结构化、零凭据回显。
    #[error("target domain is invalid")]
    InvalidTargetDomain,

    #[error("no cookies matched the {domain_count} requested target domain(s)")]
    NoMatchingCookies { domain_count: usize },

    #[error("browser cookie record is not usable: {reason}")]
    InvalidCookieRecord { reason: String },

    #[error("cookie decryption key is unavailable: {reason}")]
    KeyUnavailable { reason: String },

    #[error("cookie encryption scheme is not supported on this host: {reason}")]
    UnsupportedCookieEncryption { reason: String },
}

impl BrowserReadError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::BrowserRootsMissing => "browser_roots_missing",
            Self::NoBrowserProfilesFound => "no_browser_profiles_found",
            Self::BrowserRootMissing { .. } => "browser_root_missing",
            Self::LocalStateUnreadable { .. } => "local_state_unreadable",
            Self::LocalStateInvalid { .. } => "local_state_invalid",
            Self::ProfileNotFound { .. } => "profile_not_found",
            Self::InvalidProfileId => "invalid_profile_id",
            Self::CookieDatabaseMissing { .. } => "cookie_database_missing",
            Self::CookieDatabaseUnreadable { .. } => "cookie_database_unreadable",
            Self::PermissionDenied => "browser_permission_denied",
            Self::CookieDatabaseLocked => "cookie_database_locked",
            Self::DecryptionFailed { .. } => "cookie_decryption_failed",
            Self::NoTargetDomains => "no_target_domains",
            Self::InvalidTargetDomain { .. } => "invalid_target_domain",
            Self::NoMatchingCookies { .. } => "no_site_cookies_found",
            Self::InvalidCookieRecord { .. } => "invalid_cookie_record",
            Self::KeyUnavailable { .. } => "cookie_key_unavailable",
            Self::UnsupportedCookieEncryption { .. } => "unsupported_cookie_encryption",
        }
    }

    /// 权限拒绝与数据库占用都可能通过"用户授权后重试"或"稍后重试"恢复。
    pub fn retryable(&self) -> bool {
        matches!(self, Self::PermissionDenied | Self::CookieDatabaseLocked)
    }

    /// 用户可读的恢复建议，供前端向导直接展示。
    pub fn recovery_hint(&self) -> Option<&'static str> {
        match self {
            Self::BrowserRootsMissing | Self::BrowserRootMissing { .. } => {
                Some("请确认本机已安装并至少启动过一次 Chrome 或 Edge。")
            }
            Self::NoBrowserProfilesFound => {
                Some("请在 Chrome 或 Edge 中至少创建并使用一个 Profile 后再试。")
            }
            Self::PermissionDenied => Some("请在系统设置中授予本应用访问浏览器数据的权限后重试。"),
            Self::CookieDatabaseLocked => Some("浏览器正在写入数据，请稍后重试。"),
            Self::NoMatchingCookies { .. } => {
                Some("所选 Profile 中未检测到目标站点登录态，请确认已在该 Profile 登录后再试。")
            }
            Self::ProfileNotFound { .. } => Some("请重新扫描本机浏览器 Profile 列表后再次选择。"),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "error_tests.rs"]
mod tests;
