use super::error::BrowserReadError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_COOKIE_NAME_BYTES: usize = 256;
pub const MAX_COOKIE_VALUE_BYTES: usize = 8 * 1024;
pub const MAX_COOKIE_DOMAIN_BYTES: usize = 253;
pub const MAX_COOKIE_PATH_BYTES: usize = 1024;

/// Cookie 的 `SameSite` 语义，与 Chromium Cookie 库的整数编码一一对应。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CookieSameSite {
    /// 未声明（Chromium `-1`），由浏览器默认策略决定。
    #[default]
    Unspecified,
    /// `SameSite=None`（Chromium `0`），跨站请求也会发送。
    NoRestriction,
    /// `SameSite=Lax`（Chromium `1`）。
    Lax,
    /// `SameSite=Strict`（Chromium `2`）。
    Strict,
}

impl CookieSameSite {
    pub fn from_chromium(value: i64) -> Self {
        match value {
            0 => Self::NoRestriction,
            1 => Self::Lax,
            2 => Self::Strict,
            _ => Self::Unspecified,
        }
    }

    pub fn as_chromium(self) -> i64 {
        match self {
            Self::Unspecified => -1,
            Self::NoRestriction => 0,
            Self::Lax => 1,
            Self::Strict => 2,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unspecified => "unspecified",
            Self::NoRestriction => "none",
            Self::Lax => "lax",
            Self::Strict => "strict",
        }
    }

    /// 解析 `SameSite` 的文本取值，兼容浏览器导出扩展的多种写法。
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "" | "unspecified" | "default" => Some(Self::Unspecified),
            "none" | "no_restriction" | "norestriction" => Some(Self::NoRestriction),
            "lax" => Some(Self::Lax),
            "strict" => Some(Self::Strict),
            _ => None,
        }
    }
}

impl fmt::Display for CookieSameSite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一条完整属性的浏览器 Cookie。
///
/// 值字段刻意不派生 `Serialize`，也不进入 `Debug` 输出：凭据只能经由
/// [`BrowserCookie::value`] 显式取出，避免 `tracing` / 任务快照顺手把明文带出去。
#[derive(Clone, PartialEq, Eq)]
pub struct BrowserCookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    http_only: bool,
    secure: bool,
    same_site: CookieSameSite,
    expires_at: Option<DateTime<Utc>>,
    host_only: bool,
}

impl BrowserCookie {
    /// 构造并校验一条 Cookie。域名会被归一化为小写、无前导点的形式，
    /// 是否 host-only 由 [`BrowserCookie::with_host_only`] 单独表达。
    pub fn new(
        name: impl Into<String>,
        value: impl Into<String>,
        domain: impl Into<String>,
        path: impl Into<String>,
    ) -> Result<Self, BrowserReadError> {
        let name = name.into();
        validate_cookie_name(&name)?;
        let value = value.into();
        if value.len() > MAX_COOKIE_VALUE_BYTES {
            return Err(BrowserReadError::InvalidCookieRecord {
                reason: "cookie value exceeds the size limit".to_string(),
            });
        }
        if value.chars().any(|ch| ch.is_control()) {
            return Err(BrowserReadError::InvalidCookieRecord {
                reason: "cookie value contains control characters".to_string(),
            });
        }
        let domain = domain.into();
        let domain = normalize_cookie_domain(&domain)?;
        let path = path.into();
        let path = normalize_cookie_path(&path)?;
        Ok(Self {
            name,
            value,
            domain,
            path,
            http_only: false,
            secure: false,
            same_site: CookieSameSite::Unspecified,
            expires_at: None,
            host_only: false,
        })
    }

    pub fn with_security(
        mut self,
        http_only: bool,
        secure: bool,
        same_site: CookieSameSite,
    ) -> Self {
        self.http_only = http_only;
        self.secure = secure;
        self.same_site = same_site;
        self
    }

    pub fn with_expiry(mut self, expires_at: Option<DateTime<Utc>>) -> Self {
        self.expires_at = expires_at;
        self
    }

    /// `host_only` 对应 Chromium `host_key` 是否带前导点：`true` 表示 Cookie
    /// 只发给精确主机，`false` 表示同域子域共享。
    pub fn with_host_only(mut self, host_only: bool) -> Self {
        self.host_only = host_only;
        self
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// 凭据明文。调用方必须确保它只流向凭据存储或隔离 Profile 注入，
    /// 绝不流向日志、错误消息与任务快照。
    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn domain(&self) -> &str {
        &self.domain
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn http_only(&self) -> bool {
        self.http_only
    }

    pub fn secure(&self) -> bool {
        self.secure
    }

    pub fn same_site(&self) -> CookieSameSite {
        self.same_site
    }

    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        self.expires_at
    }

    pub fn is_session(&self) -> bool {
        self.expires_at.is_none()
    }

    pub fn host_only(&self) -> bool {
        self.host_only
    }

    /// 是否是 `__Host-` 前缀 Cookie：必须 Secure、Path=/ 且不带 Domain 属性。
    ///
    /// 前缀按 RFC 6265bis 大小写敏感匹配（`__host-` 不是合法前缀）。
    pub fn is_host_prefixed(&self) -> bool {
        self.name.starts_with("__Host-")
    }

    /// 是否是 `__Secure-` 前缀 Cookie：必须 Secure。
    pub fn is_secure_prefixed(&self) -> bool {
        self.name.starts_with("__Secure-")
    }

    /// 序列化为 `name=value` 请求头片段。返回值是凭据明文，禁止进入日志。
    pub fn to_header_pair(&self) -> String {
        format!("{}={}", self.name, self.value)
    }

    /// 按 Cookie 前缀约束收敛安全属性（`__Host-` / `__Secure-`）。
    ///
    /// `__Host-` 前缀在协议上要求 Secure + Path=/ + 无 Domain 属性，手工粘贴与
    /// 外部导出数据经常缺失这些约束，这里统一补齐，避免注入隔离 Profile 后被浏览器丢弃。
    pub(crate) fn enforce_prefix_constraints(mut self) -> Self {
        if self.is_host_prefixed() {
            self.secure = true;
            self.host_only = true;
            self.path = "/".to_string();
        } else if self.is_secure_prefixed() {
            self.secure = true;
        }
        self
    }

    fn same_identity(&self, other: &Self) -> bool {
        self.name == other.name && self.domain == other.domain && self.path == other.path
    }
}

impl fmt::Debug for BrowserCookie {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserCookie")
            .field("name", &self.name)
            .field("value", &Redacted::new(&self.value))
            .field("domain", &self.domain)
            .field("path", &self.path)
            .field("http_only", &self.http_only)
            .field("secure", &self.secure)
            .field("same_site", &self.same_site)
            .field("expires_at", &self.expires_at)
            .field("host_only", &self.host_only)
            .finish()
    }
}

/// 一组已标准化、按 `(name, domain, path)` 去重的 Cookie。
///
/// `Debug` 输出只包含数量与 Cookie 名，不包含任何取值。
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CookieJar {
    cookies: Vec<BrowserCookie>,
}

impl CookieJar {
    pub fn new(cookies: Vec<BrowserCookie>) -> Self {
        let mut collected: Vec<BrowserCookie> = Vec::with_capacity(cookies.len());
        for cookie in cookies {
            match collected
                .iter()
                .position(|existing| existing.same_identity(&cookie))
            {
                Some(index) => collected[index] = cookie,
                None => collected.push(cookie),
            }
        }
        Self { cookies: collected }
    }

    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cookies.len()
    }

    pub fn iter(&self) -> std::slice::Iter<'_, BrowserCookie> {
        self.cookies.iter()
    }

    pub fn cookies(&self) -> &[BrowserCookie] {
        &self.cookies
    }

    pub fn into_vec(self) -> Vec<BrowserCookie> {
        self.cookies
    }

    pub fn get(&self, name: &str) -> Option<&BrowserCookie> {
        self.cookies.iter().find(|cookie| cookie.name == name)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// 尽早上限时间：用于推断整组登录态的有效期。会话语义 Cookie 不参与。
    pub fn earliest_expiry(&self) -> Option<DateTime<Utc>> {
        self.cookies
            .iter()
            .filter_map(|cookie| cookie.expires_at)
            .min()
    }

    /// 拼装请求 `Cookie` 头。返回值是凭据明文，禁止进入日志。
    pub fn to_cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(BrowserCookie::to_header_pair)
            .collect::<Vec<_>>()
            .join("; ")
    }
}

impl fmt::Debug for CookieJar {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.cookies.iter().map(BrowserCookie::name).collect();
        formatter
            .debug_struct("CookieJar")
            .field("count", &self.cookies.len())
            .field("names", &names)
            .finish()
    }
}

impl IntoIterator for CookieJar {
    type Item = BrowserCookie;
    type IntoIter = std::vec::IntoIter<BrowserCookie>;

    fn into_iter(self) -> Self::IntoIter {
        self.cookies.into_iter()
    }
}

impl<'a> IntoIterator for &'a CookieJar {
    type Item = &'a BrowserCookie;
    type IntoIter = std::slice::Iter<'a, BrowserCookie>;

    fn into_iter(self) -> Self::IntoIter {
        self.cookies.iter()
    }
}

/// 用于 `Debug` 的脱敏包装：只保留字节长度，绝不输出内容。
pub(crate) struct Redacted {
    len: usize,
}

impl Redacted {
    pub(crate) fn new(secret: &str) -> Self {
        Self { len: secret.len() }
    }
}

impl fmt::Debug for Redacted {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "[redacted:{}b]", self.len)
    }
}

fn validate_cookie_name(name: &str) -> Result<(), BrowserReadError> {
    if name.is_empty() {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie name is empty".to_string(),
        });
    }
    if name.len() > MAX_COOKIE_NAME_BYTES {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie name exceeds the size limit".to_string(),
        });
    }
    let invalid = name
        .chars()
        .any(|ch| ch.is_control() || matches!(ch, '=' | ';' | ',' | ' ' | '"' | '\\' | '\u{7f}'));
    if invalid {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie name contains reserved characters".to_string(),
        });
    }
    Ok(())
}

pub(super) fn normalize_cookie_domain(domain: &str) -> Result<String, BrowserReadError> {
    let trimmed = domain.trim().trim_start_matches('.').trim_end_matches('.');
    if trimmed.is_empty() {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie domain is empty".to_string(),
        });
    }
    if trimmed.len() > MAX_COOKIE_DOMAIN_BYTES {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie domain exceeds the size limit".to_string(),
        });
    }
    let invalid = trimmed.chars().any(|ch| {
        ch.is_control()
            || ch.is_whitespace()
            || matches!(ch, '/' | '\\' | ':' | '@' | '?' | '#' | ';' | ',' | '*')
    });
    if invalid || trimmed.contains("..") {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie domain is not a valid host".to_string(),
        });
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn normalize_cookie_path(path: &str) -> Result<String, BrowserReadError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok("/".to_string());
    }
    if !trimmed.starts_with('/') {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie path must start with '/'".to_string(),
        });
    }
    if trimmed.len() > MAX_COOKIE_PATH_BYTES {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie path exceeds the size limit".to_string(),
        });
    }
    if trimmed.chars().any(|ch| ch.is_control() || ch == ';') {
        return Err(BrowserReadError::InvalidCookieRecord {
            reason: "cookie path contains reserved characters".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
#[path = "cookie_tests.rs"]
mod tests;
