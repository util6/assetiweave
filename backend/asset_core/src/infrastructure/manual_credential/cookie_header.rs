use super::error::ManualCredentialError;
use crate::backend::infrastructure::system_browser::cookie::BrowserCookie;
use crate::backend::infrastructure::system_browser::domain_filter::normalize_target_domain;
use crate::backend::infrastructure::system_browser::error::BrowserReadError;

/// 解析原始 `Cookie` 请求头。
///
/// 请求头本身不携带域名信息，因此必须由调用方给出目标站点主域：
/// 所有 Cookie 都会被归属到该主机的 `/` 路径并标记为 host-only。
pub fn parse(
    input: &str,
    default_domain: &str,
) -> Result<Vec<BrowserCookie>, ManualCredentialError> {
    let pairs = parse_pairs(input)?;
    let domain = resolve_domain(default_domain)?;

    let mut cookies = Vec::with_capacity(pairs.len());
    for (name, value) in pairs {
        let cookie = BrowserCookie::new(name, value, domain.clone(), "/")
            .map_err(map_cookie_error)?
            .with_host_only(true);
        cookies.push(cookie);
    }
    Ok(cookies)
}

/// 解析 `a=1; b=2` 形式的键值对，供 cURL 内嵌 `Cookie:` 头复用。
pub(crate) fn parse_pairs(input: &str) -> Result<Vec<(String, String)>, ManualCredentialError> {
    let trimmed = strip_header_name(input.trim());
    if trimmed.is_empty() {
        return Err(ManualCredentialError::NoCookiesFound);
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(ManualCredentialError::CookieHeaderInvalid {
            reason: "input spans multiple lines".to_string(),
        });
    }

    let mut pairs = Vec::new();
    for segment in trimmed.split(';') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let Some((name, value)) = segment.split_once('=') else {
            return Err(ManualCredentialError::CookieHeaderInvalid {
                reason: "a cookie pair is missing '='".to_string(),
            });
        };
        let name = name.trim();
        if name.is_empty() {
            return Err(ManualCredentialError::CookieHeaderInvalid {
                reason: "a cookie pair has an empty name".to_string(),
            });
        }
        pairs.push((name.to_string(), unquote(value.trim()).to_string()));
    }

    if pairs.is_empty() {
        return Err(ManualCredentialError::NoCookiesFound);
    }
    Ok(pairs)
}

fn resolve_domain(default_domain: &str) -> Result<String, ManualCredentialError> {
    if default_domain.trim().is_empty() {
        return Err(ManualCredentialError::DomainMissing);
    }
    normalize_target_domain(default_domain).map_err(|_| ManualCredentialError::CookieInvalid {
        reason: "target domain is not a valid host".to_string(),
    })
}

/// 容忍用户连同 `Cookie:` 头名一起粘贴。
///
/// 使用 `get(..n)` 而不是字节切片，多字节字符落在前缀边界时不会 panic。
fn strip_header_name(input: &str) -> &str {
    const PREFIX: &str = "cookie:";
    match input.get(..PREFIX.len()) {
        Some(head) if head.eq_ignore_ascii_case(PREFIX) => input[PREFIX.len()..].trim(),
        _ => input,
    }
}

fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return &value[1..value.len() - 1];
        }
    }
    value
}

pub(super) fn map_cookie_error(error: BrowserReadError) -> ManualCredentialError {
    match error {
        BrowserReadError::InvalidCookieRecord { reason } => {
            ManualCredentialError::CookieInvalid { reason }
        }
        _ => ManualCredentialError::CookieInvalid {
            reason: "cookie entry was rejected".to_string(),
        },
    }
}

#[cfg(test)]
#[path = "cookie_header_tests.rs"]
mod tests;
