use crate::backend::domain::AccountCredentialSnapshot;
use serde_json::Value;

const MAX_PLUGIN_ERROR_CHARS: usize = 512;
const TRUNCATED_SUFFIX: &str = "... [truncated]";
const REDACTED_MARKER: &str = "[REDACTED]";

const HEADER_NAMES: &[&str] = &[
    "proxy-authorization:",
    "authorization:",
    "set-cookie:",
    "cookie:",
    "x-api-key:",
    "x-auth-token:",
    "x-session-token:",
    "x-csrf-token:",
];

const KV_KEYS: &[&str] = &[
    "access_token=",
    "refresh_token=",
    "id_token=",
    "authorization=",
    "set-cookie=",
    "cookie=",
    "session_id=",
    "sessionid=",
    "session=",
    "cf_clearance=",
    "credentials=",
    "credential=",
    "password=",
    "passwd=",
    "api_key=",
    "apikey=",
    "secret=",
    "token=",
    "auth=",
    "sid=",
];

const JSON_KEYS: &[&str] = &[
    "access_token",
    "accesstoken",
    "refresh_token",
    "refreshtoken",
    "id_token",
    "idtoken",
    "authorization",
    "set-cookie",
    "cookie",
    "cookies",
    "session_id",
    "sessionid",
    "session",
    "cf_clearance",
    "credentials",
    "credential",
    "password",
    "passwd",
    "api_key",
    "apikey",
    "secret",
    "token",
    "auth",
    "sid",
];

pub fn sanitize_plugin_error_message(raw: &str) -> String {
    sanitize_plugin_error_text(raw, None)
}

pub fn sanitize_plugin_error_text(
    raw: &str,
    credentials: Option<&AccountCredentialSnapshot>,
) -> String {
    let mut text = raw.to_string();

    if let Some(creds) = credentials {
        text = redact_known_credentials(&text, creds);
    }
    text = redact_headers(&text);
    text = redact_bearer_tokens(&text);
    text = redact_sk_tokens(&text);
    text = redact_kv_pairs(&text);
    text = redact_json_string_fields(&text);

    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= MAX_PLUGIN_ERROR_CHARS {
        return normalized;
    }
    let keep = MAX_PLUGIN_ERROR_CHARS.saturating_sub(TRUNCATED_SUFFIX.chars().count());
    let prefix: String = normalized.chars().take(keep).collect();
    format!("{prefix}{TRUNCATED_SUFFIX}")
}

fn redact_known_credentials(text: &str, creds: &AccountCredentialSnapshot) -> String {
    let mut result = text.to_string();
    let mut exact_secrets: Vec<String> = Vec::new();

    if let Some(jar) = creds.cookie_jar.as_ref() {
        for cookie in &jar.cookies {
            let name = cookie.name.trim();
            let value = cookie.value.trim();
            if !name.is_empty() && !value.is_empty() {
                exact_secrets.push(format!("{name}={value}"));
            }
            if value.len() >= 6 {
                exact_secrets.push(value.to_string());
            }
        }
    }
    if let Some(api_key) = creds.api_key.as_deref().map(str::trim) {
        if api_key.len() >= 6 {
            exact_secrets.push(api_key.to_string());
        }
    }
    if let Some(oauth) = creds.oauth.as_ref() {
        if oauth.access_token.trim().len() >= 6 {
            exact_secrets.push(oauth.access_token.trim().to_string());
        }
        if let Some(rt) = oauth.refresh_token.as_deref().map(str::trim) {
            if rt.len() >= 6 {
                exact_secrets.push(rt.to_string());
            }
        }
    }
    if let Some(ext) = creds.extension.as_ref() {
        collect_json_secrets(ext, &mut exact_secrets);
    }

    exact_secrets.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    exact_secrets.dedup();
    for secret in exact_secrets {
        if result.contains(&secret) {
            result = result.replace(&secret, REDACTED_MARKER);
        }
    }
    result
}

fn collect_json_secrets(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.len() >= 6 {
                out.push(trimmed.to_string());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_json_secrets(item, out);
            }
        }
        Value::Object(map) => {
            for val in map.values() {
                collect_json_secrets(val, out);
            }
        }
        _ => {}
    }
}

fn is_boundary_before(text: &str, idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let Some(ch) = text[..idx].chars().next_back() else {
        return true;
    };
    !ch.is_ascii_alphanumeric() && ch != '_' && ch != '-'
}

fn redact_headers(text: &str) -> String {
    let mut result = text.to_string();
    for header in HEADER_NAMES {
        let mut cursor = 0;
        loop {
            let lower = result.to_ascii_lowercase();
            let Some(rel) = lower[cursor..].find(header) else {
                break;
            };
            let start = cursor + rel;
            if !is_boundary_before(&result, start) {
                cursor = start + header.len();
                continue;
            }
            let enclosing_quote = result[..start]
                .chars()
                .next_back()
                .filter(|c| *c == '"' || *c == '\'');
            let enclosing_paren = result[..start].ends_with('(');

            let after_colon = start + header.len();
            let spaces = result[after_colon..]
                .bytes()
                .take_while(|b| *b == b' ' || *b == b'\t')
                .count();
            let val_start = after_colon + spaces;
            let rest = &result[val_start..];
            let val_len = rest
                .find(|c: char| {
                    c == '\r'
                        || c == '\n'
                        || enclosing_quote.is_some_and(|q| c == q)
                        || (enclosing_paren && c == ')')
                })
                .unwrap_or(rest.len());
            if val_len > 0 {
                result.replace_range(val_start..val_start + val_len, REDACTED_MARKER);
                cursor = val_start + REDACTED_MARKER.len();
            } else {
                cursor = val_start;
            }
        }
    }
    result
}

fn redact_bearer_tokens(text: &str) -> String {
    let mut result = text.to_string();
    let mut cursor = 0;
    loop {
        let lower = result.to_ascii_lowercase();
        let Some(rel) = lower[cursor..].find("bearer ") else {
            break;
        };
        let start = cursor + rel;
        if !is_boundary_before(&result, start) {
            cursor = start + 7;
            continue;
        }
        let val_start = start + 7;
        let spaces = result[val_start..]
            .bytes()
            .take_while(|b| *b == b' ' || *b == b'\t')
            .count();
        let tok_start = val_start + spaces;
        let rest = &result[tok_start..];
        let tok_len = rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(c, ',' | ';' | '"' | '\'' | ')' | ']' | '}' | '\r' | '\n')
            })
            .unwrap_or(rest.len());
        if tok_len > 0 {
            result.replace_range(tok_start..tok_start + tok_len, REDACTED_MARKER);
            cursor = tok_start + REDACTED_MARKER.len();
        } else {
            cursor = tok_start;
        }
    }
    result
}

fn redact_sk_tokens(text: &str) -> String {
    let mut result = text.to_string();
    let mut cursor = 0;
    while let Some(rel) = result[cursor..].find("sk-") {
        let start = cursor + rel;
        if !is_boundary_before(&result, start) {
            cursor = start + 3;
            continue;
        }
        let rest = &result[start..];
        let end = rest
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        ',' | ';' | '"' | '\'' | ')' | ']' | '}' | '&' | '\r' | '\n'
                    )
            })
            .unwrap_or(rest.len());
        if end >= 10 {
            result.replace_range(start..start + end, REDACTED_MARKER);
            cursor = start + REDACTED_MARKER.len();
        } else {
            cursor = start + 3;
        }
    }
    result
}

fn redact_kv_pairs(text: &str) -> String {
    let mut result = text.to_string();

    for key in KV_KEYS {
        let mut cursor = 0;
        loop {
            let lower = result.to_ascii_lowercase();
            let Some(rel) = lower[cursor..].find(key) else {
                break;
            };
            let start = cursor + rel;
            if !is_boundary_before(&result, start) {
                cursor = start + key.len();
                continue;
            }
            let val_start = start + key.len();
            let rest = &result[val_start..];
            let val_len = rest
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '&' | ';' | ',' | '"' | '\'' | ')' | ']' | '}' | '\r' | '\n'
                        )
                })
                .unwrap_or(rest.len());
            if val_len > 0 {
                result.replace_range(val_start..val_start + val_len, REDACTED_MARKER);
                cursor = val_start + REDACTED_MARKER.len();
            } else {
                cursor = val_start;
            }
        }
    }

    for prefix in ["__host-", "__secure-"] {
        let mut cursor = 0;
        loop {
            let lower = result.to_ascii_lowercase();
            let Some(rel) = lower[cursor..].find(prefix) else {
                break;
            };
            let start = cursor + rel;
            if !is_boundary_before(&result, start) {
                cursor = start + prefix.len();
                continue;
            }
            let after_prefix = &result[start + prefix.len()..];
            let Some(eq_rel) = after_prefix.find('=') else {
                cursor = start + prefix.len();
                continue;
            };
            let name_part = &after_prefix[..eq_rel];
            if name_part.is_empty()
                || name_part
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, ';' | ',' | '"' | '\'' | '&'))
            {
                cursor = start + prefix.len();
                continue;
            }
            let val_start = start + prefix.len() + eq_rel + 1;
            let rest = &result[val_start..];
            let val_len = rest
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(
                            c,
                            '&' | ';' | ',' | '"' | '\'' | ')' | ']' | '}' | '\r' | '\n'
                        )
                })
                .unwrap_or(rest.len());
            if val_len > 0 {
                result.replace_range(val_start..val_start + val_len, REDACTED_MARKER);
                cursor = val_start + REDACTED_MARKER.len();
            } else {
                cursor = val_start;
            }
        }
    }

    result
}

fn redact_json_string_fields(text: &str) -> String {
    let mut result = text.to_string();
    for key in JSON_KEYS {
        let pattern = format!("\"{key}\"");
        let mut cursor = 0;
        loop {
            let lower = result.to_ascii_lowercase();
            let Some(rel) = lower[cursor..].find(&pattern) else {
                break;
            };
            let key_start = cursor + rel;
            let mut pos = key_start + pattern.len();
            while pos < result.len() && result.as_bytes()[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos >= result.len() || result.as_bytes()[pos] != b':' {
                cursor = key_start + pattern.len();
                continue;
            }
            pos += 1;
            while pos < result.len() && result.as_bytes()[pos].is_ascii_whitespace() {
                pos += 1;
            }
            if pos >= result.len() || result.as_bytes()[pos] != b'"' {
                cursor = pos;
                continue;
            }
            let val_start = pos + 1;
            let bytes = result.as_bytes();
            let mut val_end = val_start;
            while val_end < bytes.len() {
                if bytes[val_end] == b'\\' {
                    val_end += 2;
                    continue;
                }
                if bytes[val_end] == b'"' {
                    break;
                }
                val_end += 1;
            }
            if val_end < bytes.len() && val_end > val_start {
                result.replace_range(val_start..val_end, REDACTED_MARKER);
                cursor = val_start + REDACTED_MARKER.len() + 1;
            } else {
                cursor = val_start;
            }
        }
    }
    result
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod tests;
