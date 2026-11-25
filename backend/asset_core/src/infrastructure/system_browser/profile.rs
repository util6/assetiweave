use super::cookie::CookieJar;
use super::engine::BrowserEngine;
use super::error::BrowserReadError;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fmt;

/// 第一步静默枚举产出的 Profile 元数据。
///
/// 全部字段都来自 `Local State` 普通元数据与目录名，不包含任何 Cookie 信息。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserProfile {
    /// `chrome` | `edge`
    pub engine: BrowserEngine,
    /// 用户数据目录内的 Profile 目录名，如 `Default` / `Profile 1`。
    pub profile_id: String,
    /// 面向用户的 Profile 名称；缺失时回退为 `profile_id`。
    pub profile_name: String,
    /// 关联的 Google / Microsoft 账号邮箱（可能为空）。
    pub account_email: Option<String>,
    /// 头像线索（Chromium `avatar_icon` 资源标识），仅供前端挑选视觉区分。
    pub avatar_hint: Option<String>,
    /// 该浏览器是否为本机操作系统的默认浏览器。
    pub is_default_browser: bool,
    /// 是否是该浏览器最近使用的 Profile（`Local State` 的 `profile.last_used`）。
    pub is_last_used: bool,
}

impl BrowserProfile {
    /// 前端展示用的一行标题，如 `Chrome · Work (a@b.com)`。
    pub fn display_label(&self) -> String {
        let mut label = format!("{} · {}", self.engine.display_name(), self.profile_name);
        if let Some(email) = self.account_email.as_deref() {
            label.push_str(&format!(" ({email})"));
        }
        label
    }
}

/// 第二步定向读取所需要的 Profile 定位信息。
///
/// 构造时即完成 `profile_id` 校验，拒绝路径分隔符与 `..` 等越界片段，
/// 确保用户可选的 Profile 标识无法把读取路径带出浏览器用户数据目录。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BrowserProfileTarget {
    engine: BrowserEngine,
    profile_id: String,
}

impl BrowserProfileTarget {
    pub fn new(
        engine: BrowserEngine,
        profile_id: impl Into<String>,
    ) -> Result<Self, BrowserReadError> {
        let profile_id = profile_id.into();
        validate_profile_id(&profile_id)?;
        Ok(Self { engine, profile_id })
    }

    pub fn engine(&self) -> BrowserEngine {
        self.engine
    }

    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }
}

impl fmt::Display for BrowserProfileTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.engine.as_str(), self.profile_id)
    }
}

/// 第二步定向读取的产物：经过域名白名单过滤并解密后的 Cookie 集合。
#[derive(Clone, PartialEq, Eq)]
pub struct BrowserCookieSnapshot {
    pub engine: BrowserEngine,
    pub profile_id: String,
    pub cookies: CookieJar,
    /// 因解密失败而跳过的 Cookie 条数（用于诊断，不含任何敏感信息）。
    pub undecryptable: usize,
}

impl BrowserCookieSnapshot {
    pub fn new(
        engine: BrowserEngine,
        profile_id: impl Into<String>,
        cookies: CookieJar,
        undecryptable: usize,
    ) -> Self {
        Self {
            engine,
            profile_id: profile_id.into(),
            cookies,
            undecryptable,
        }
    }

    /// 整组登录态的尽早上限时间。
    pub fn expires_at(&self) -> Option<DateTime<Utc>> {
        self.cookies.earliest_expiry()
    }
}

impl fmt::Debug for BrowserCookieSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BrowserCookieSnapshot")
            .field("engine", &self.engine)
            .field("profile_id", &self.profile_id)
            .field("cookies", &self.cookies)
            .field("undecryptable", &self.undecryptable)
            .finish()
    }
}

/// Profile 目录名必须是用户数据目录下的单个路径片段。
fn validate_profile_id(profile_id: &str) -> Result<(), BrowserReadError> {
    if is_valid_profile_id(profile_id) {
        Ok(())
    } else {
        Err(BrowserReadError::InvalidProfileId)
    }
}

pub(super) fn is_valid_profile_id(profile_id: &str) -> bool {
    let trimmed = profile_id.trim();
    if trimmed.is_empty() || trimmed.len() > 128 || trimmed != profile_id {
        return false;
    }
    let invalid = trimmed.chars().any(|ch| {
        ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    });
    !(invalid || trimmed == "." || trimmed == "..")
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
