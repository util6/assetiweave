//! 手动凭据解析底座（Issue #262）。
//!
//! 用户可能粘贴三种形态的凭据：浏览器 DevTools 的 `Copy as cURL`、原始
//! `Cookie` 请求头、浏览器导出扩展的 JSON Cookie 数组。本模块把它们统一解析为
//! [`CookieJar`]，供 `AppService` 走与浏览器导入完全相同的 `whoami` 校验与托管管道。
//!
//! 安全红线：
//!
//! - **绝不执行任何外部命令**：cURL 文本只做纯文本词法解析，`$`、反引号、管道、
//!   重定向、`$(...)` 全部按普通字符处理，不展开、不执行；
//! - **绝不泄漏明文**：解析失败只返回结构化错误码与"位置/字段名"级原因，
//!   绝不回显输入片段；[`ManualCredential`] 的 `Debug` 也不输出 Cookie 取值；
//! - **绝不读取本地文件**：`-b @cookies.txt` 一类引用本地文件的输入被显式拒绝。

pub mod cookie_header;
pub mod curl;
pub mod error;
pub mod json_cookies;

use crate::backend::infrastructure::system_browser::{BrowserCookie, CookieJar};
use std::fmt;

pub use error::ManualCredentialError;

/// 手动输入长度上限：1 MiB。超过即拒绝，避免超大文本拖垮解析与日志路径。
pub const MAX_MANUAL_INPUT_BYTES: usize = 1024 * 1024;

/// 手动输入的格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManualCredentialFormat {
    /// DevTools `Copy as cURL` 命令。
    Curl,
    /// 原始 `Cookie` 请求头（`a=1; b=2`）。
    CookieHeader,
    /// 浏览器导出扩展的 JSON Cookie 数组。
    Json,
}

impl ManualCredentialFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Curl => "curl",
            Self::CookieHeader => "cookie_header",
            Self::Json => "json",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "curl" => Some(Self::Curl),
            "cookie" | "cookie_header" | "header" | "cookieheader" => Some(Self::CookieHeader),
            "json" | "json_cookies" | "jsoncookies" => Some(Self::Json),
            _ => None,
        }
    }
}

/// 解析产物：一组标准化 Cookie，加上可选的请求上下文。
#[derive(Clone, PartialEq, Eq)]
pub struct ManualCredential {
    format: ManualCredentialFormat,
    cookies: CookieJar,
    user_agent: Option<String>,
    request_host: Option<String>,
}

impl ManualCredential {
    pub fn format(&self) -> ManualCredentialFormat {
        self.format
    }

    pub fn cookies(&self) -> &CookieJar {
        &self.cookies
    }

    /// 从 cURL 中提取到的 `User-Agent`，可用于后续 `whoami` 复核。
    pub fn user_agent(&self) -> Option<&str> {
        self.user_agent.as_deref()
    }

    /// cURL 请求的目标主机（只保留 host，绝不含路径、查询串或片段）。
    pub fn request_host(&self) -> Option<&str> {
        self.request_host.as_deref()
    }

    pub fn cookie_count(&self) -> usize {
        self.cookies.len()
    }

    pub fn into_cookies(self) -> CookieJar {
        self.cookies
    }
}

impl fmt::Debug for ManualCredential {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ManualCredential")
            .field("format", &self.format)
            .field("cookies", &self.cookies)
            .field("user_agent", &self.user_agent)
            .field("request_host", &self.request_host)
            .finish()
    }
}

/// 解析手动输入的凭据。
///
/// `format` 为 `None` 时按输入形态自动识别；`default_domain` 是目标站点的主域，
/// 用于补齐原始 `Cookie` 头这类不携带域名信息的输入。
pub fn parse_manual_credential(
    input: &str,
    format: Option<ManualCredentialFormat>,
    default_domain: &str,
) -> Result<ManualCredential, ManualCredentialError> {
    if input.trim().is_empty() {
        return Err(ManualCredentialError::EmptyInput);
    }
    if input.len() > MAX_MANUAL_INPUT_BYTES {
        return Err(ManualCredentialError::InputTooLarge {
            limit: MAX_MANUAL_INPUT_BYTES,
        });
    }

    let format = match format {
        Some(format) => format,
        None => detect_format(input).ok_or(ManualCredentialError::FormatUnrecognized)?,
    };

    let parsed = match format {
        ManualCredentialFormat::Curl => curl::parse(input, default_domain)?,
        ManualCredentialFormat::CookieHeader => ParsedManual {
            cookies: cookie_header::parse(input, default_domain)?,
            ..ParsedManual::default()
        },
        ManualCredentialFormat::Json => ParsedManual {
            cookies: json_cookies::parse(input, default_domain)?,
            ..ParsedManual::default()
        },
    };

    // `__Host-` / `__Secure-` 前缀约束在这里统一补齐，避免三个解析器各写一份。
    let cookies: Vec<BrowserCookie> = parsed
        .cookies
        .into_iter()
        .map(BrowserCookie::enforce_prefix_constraints)
        .collect();

    if cookies.is_empty() {
        return Err(ManualCredentialError::NoCookiesFound);
    }

    Ok(ManualCredential {
        format,
        cookies: CookieJar::new(cookies),
        user_agent: parsed.user_agent,
        request_host: parsed.request_host,
    })
}

/// 自动识别输入格式。
pub fn detect_format(input: &str) -> Option<ManualCredentialFormat> {
    let trimmed = input.trim_start();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        return Some(ManualCredentialFormat::Json);
    }
    if looks_like_curl_command(trimmed) {
        return Some(ManualCredentialFormat::Curl);
    }
    if trimmed.contains('=') {
        return Some(ManualCredentialFormat::CookieHeader);
    }
    None
}

fn looks_like_curl_command(input: &str) -> bool {
    let Some(first_line) = input.lines().next() else {
        return false;
    };
    let first_line = first_line.trim_start();
    let first_line = first_line
        .strip_prefix("$ ")
        .or_else(|| first_line.strip_prefix("> "))
        .unwrap_or(first_line);
    let Some(token) = first_line.split_whitespace().next() else {
        return false;
    };
    token == "curl" || token.ends_with("/curl") || token.ends_with("\\curl")
}

/// 各格式解析器的公共产物。
#[derive(Debug, Default)]
pub(crate) struct ParsedManual {
    pub(crate) cookies: Vec<BrowserCookie>,
    pub(crate) user_agent: Option<String>,
    pub(crate) request_host: Option<String>,
}

#[cfg(test)]
#[path = "manual_credential_tests.rs"]
mod tests;
