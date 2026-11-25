use super::cookie_header::map_cookie_error;
use super::error::ManualCredentialError;
use crate::backend::infrastructure::system_browser::cookie::{BrowserCookie, CookieSameSite};
use crate::backend::infrastructure::system_browser::domain_filter::{
    is_same_site, normalize_target_domain,
};
use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;

/// 单次导入允许的最大 Cookie 条目数，防止超大导出文件拖垮解析。
pub const MAX_COOKIE_ENTRIES: usize = 1000;

/// 解析浏览器导出扩展常见的 JSON Cookie 数组。
///
/// 兼容两种外壳：顶层数组，或 `{ "cookies": [...] }`；字段命名同时接受
/// `httpOnly` / `http_only`、`sameSite` / `same_site`、`expirationDate`（秒浮点）
/// 与 `expires`（秒浮点或 RFC3339 文本）。
pub fn parse(
    input: &str,
    default_domain: &str,
) -> Result<Vec<BrowserCookie>, ManualCredentialError> {
    let value: Value =
        serde_json::from_str(input).map_err(|error| ManualCredentialError::JsonInvalid {
            // 只暴露行列号，绝不回显 JSON 片段（其中可能含 Cookie 明文）。
            reason: format!(
                "invalid JSON (line {} column {})",
                error.line(),
                error.column()
            ),
        })?;

    let entries = match value {
        Value::Array(entries) => entries,
        Value::Object(mut map) => map
            .remove("cookies")
            .and_then(|cookies| match cookies {
                Value::Array(entries) => Some(entries),
                _ => None,
            })
            .ok_or_else(|| ManualCredentialError::JsonInvalid {
                reason: "object input must contain a cookies array".to_string(),
            })?,
        _ => {
            return Err(ManualCredentialError::JsonInvalid {
                reason: "top-level value must be a cookie array".to_string(),
            })
        }
    };

    if entries.len() > MAX_COOKIE_ENTRIES {
        return Err(ManualCredentialError::JsonInvalid {
            reason: format!("cookie array exceeds the {MAX_COOKIE_ENTRIES} entry limit"),
        });
    }

    let fallback_domain = if default_domain.trim().is_empty() {
        None
    } else {
        Some(normalize_target_domain(default_domain).map_err(|_| {
            ManualCredentialError::CookieInvalid {
                reason: "target domain is not a valid host".to_string(),
            }
        })?)
    };

    let mut cookies = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        cookies.push(parse_entry(entry, fallback_domain.as_deref(), index)?);
    }
    Ok(cookies)
}

fn parse_entry(
    entry: &Value,
    fallback_domain: Option<&str>,
    index: usize,
) -> Result<BrowserCookie, ManualCredentialError> {
    let object = entry
        .as_object()
        .ok_or_else(|| ManualCredentialError::CookieInvalid {
            reason: format!("entry {index} is not an object"),
        })?;

    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| ManualCredentialError::CookieInvalid {
            reason: format!("entry {index} is missing a name"),
        })?;

    let value = object
        .get("value")
        .map(scalar_to_string)
        .unwrap_or_default();

    let raw_domain = object
        .get("domain")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|domain| !domain.is_empty());
    let (domain, host_only) = match raw_domain {
        // 前导点表示同域子域共享；无前导点即 host-only。
        Some(domain) => {
            // 只接受目标站点自身/父域/子域的 Cookie，避免把别家站点的 Cookie 混进凭据罐。
            if let Some(site) = fallback_domain {
                if !is_same_site(domain, site) {
                    return Err(ManualCredentialError::CookieInvalid {
                        reason: format!(
                            "entry {index} cookie domain does not belong to the target site"
                        ),
                    });
                }
            }
            (domain.to_string(), !domain.starts_with('.'))
        }
        None => (
            fallback_domain
                .ok_or(ManualCredentialError::DomainMissing)?
                .to_string(),
            true,
        ),
    };

    let path = object
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.trim().is_empty())
        .unwrap_or("/");

    let secure = object
        .get("secure")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let http_only = object
        .get("httpOnly")
        .or_else(|| object.get("http_only"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let same_site = object
        .get("sameSite")
        .or_else(|| object.get("same_site"))
        .and_then(Value::as_str)
        .and_then(CookieSameSite::parse)
        .unwrap_or_default();

    let expires_at = object
        .get("expirationDate")
        .or_else(|| object.get("expires"))
        .and_then(parse_expiry);

    BrowserCookie::new(name, value, domain, path)
        .map(|cookie| {
            cookie
                .with_security(http_only, secure, same_site)
                .with_expiry(expires_at)
                .with_host_only(host_only)
        })
        .map_err(map_cookie_error)
}

fn scalar_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn parse_expiry(value: &Value) -> Option<DateTime<Utc>> {
    match value {
        Value::Number(number) => number.as_f64().and_then(timestamp_to_datetime),
        Value::String(text) => {
            let text = text.trim();
            if let Ok(parsed) = DateTime::parse_from_rfc3339(text) {
                return Some(parsed.with_timezone(&Utc));
            }
            text.parse::<f64>().ok().and_then(timestamp_to_datetime)
        }
        _ => None,
    }
}

/// 秒级时间戳（兼容毫秒）。非正数代表"未设置/会话"或导出工具的占位值。
fn timestamp_to_datetime(value: f64) -> Option<DateTime<Utc>> {
    if !value.is_finite() || value <= 0.0 {
        return None;
    }
    let seconds = if value > 1e12 { value / 1000.0 } else { value };
    Utc.timestamp_opt(seconds as i64, 0).single()
}

#[cfg(test)]
#[path = "json_cookies_tests.rs"]
mod tests;
