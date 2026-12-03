//! Credential scrubbing for error messages.
//!
//! Error text is shown in the UI, copied into bug reports and written to logs,
//! so a `reqwest` error string — which happily embeds the request URL — must
//! never carry a token through. [`Redacted`] enforces this by construction: its
//! only constructor runs [`redact`], so a message that has been wrapped cannot
//! leak, even if an upstream caller forgot.
//!
//! The scrubber is deliberately **fail-closed**: a phrase such as
//! `basic authentication failed` may lose its second word, because mangled
//! prose is cheaper than a leaked credential.
//!
//! | Pattern | Result |
//! | --- | --- |
//! | `Authorization: Bearer <tok>` | `Authorization: [redacted]` |
//! | `Bearer <tok>` / `Basic <tok>` / `Token <tok>` | `<scheme> [redacted]` |
//! | `https://user:<tok>@host/path` | `https://[redacted]@host/path` |
//! | `?token=<tok>&page=2` | `?token=[redacted]&page=2` |

use std::fmt;

/// Placeholder written in place of a credential.
pub const REDACTED_PLACEHOLDER: &str = "[redacted]";

/// Headers whose whole value is a credential.
const SENSITIVE_HEADERS: [&str; 8] = [
    "authorization",
    "proxy-authorization",
    "cookie",
    "set-cookie",
    "x-api-key",
    "x-auth-token",
    "x-asset-iw-api-key",
    "x-access-token",
];

/// Authentication schemes whose following word is a credential.
const CREDENTIAL_SCHEMES: [&str; 3] = ["bearer", "basic", "token"];

/// Query/form parameters whose value is a credential.
const SENSITIVE_PARAMS: [&str; 9] = [
    "token",
    "access_token",
    "refresh_token",
    "api_key",
    "apikey",
    "password",
    "secret",
    "sig",
    "signature",
];

/// A message that has already had every credential scrubbed out of it.
///
/// The wrapped string is private, so the invariant cannot be broken by
/// constructing the type with a raw `String`.
#[derive(Clone, PartialEq, Eq)]
pub struct Redacted(String);

impl Redacted {
    /// Scrubs `value` and wraps the result.
    pub fn new(value: impl Into<String>) -> Self {
        let raw: String = value.into();
        Self(redact(&raw))
    }

    /// The scrubbed text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Redacted({:?})", self.0)
    }
}

impl From<Redacted> for String {
    fn from(value: Redacted) -> Self {
        value.0
    }
}

/// Removes credentials from `input`.
///
/// Idempotent: running it over its own output is a no-op.
pub fn redact(input: &str) -> String {
    let headers = redact_headers(input);
    let schemes = redact_credential_schemes(&headers);
    let params = redact_query_params(&schemes);
    redact_userinfo(&params)
}

fn redact_headers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let sensitive = line
            .find(':')
            .map(|colon| line[..colon].trim().to_ascii_lowercase())
            .is_some_and(|name| SENSITIVE_HEADERS.contains(&name.as_str()));
        match line.find(':') {
            Some(colon) if sensitive => {
                out.push_str(&line[..colon]);
                out.push_str(": ");
                out.push_str(REDACTED_PLACEHOLDER);
            }
            _ => out.push_str(line),
        }
    }
    out
}

fn redact_credential_schemes(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while cursor < text.len() {
        if let Some(scheme_end) = match_scheme(&lower, bytes, cursor) {
            let value_start = skip_whitespace(bytes, scheme_end);
            let value_end = token_end(bytes, value_start);
            if value_end > value_start {
                out.push_str(&text[cursor..scheme_end]);
                out.push_str(&text[scheme_end..value_start]);
                out.push_str(REDACTED_PLACEHOLDER);
                cursor = value_end;
                continue;
            }
        }
        let ch = text[cursor..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        cursor += ch.len_utf8();
    }
    out
}

fn redact_query_params(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    while cursor < text.len() {
        if let Some(value_start) = match_sensitive_param(text, bytes, cursor) {
            out.push_str(&text[cursor..value_start]);
            out.push_str(REDACTED_PLACEHOLDER);
            cursor = param_value_end(bytes, value_start);
            continue;
        }
        let ch = text[cursor..].chars().next().unwrap_or('\u{fffd}');
        out.push(ch);
        cursor += ch.len_utf8();
    }
    out
}

fn redact_userinfo(text: &str) -> String {
    let Some(scheme_end) = text.find("://") else {
        return text.to_string();
    };
    let authority_start = scheme_end + 3;
    let authority_end = text[authority_start..]
        .find(['/', '?', '#', ' '])
        .map_or(text.len(), |offset| authority_start + offset);
    let Some(at) = text[authority_start..authority_end].find('@') else {
        return text.to_string();
    };
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..authority_start]);
    out.push_str(REDACTED_PLACEHOLDER);
    out.push('@');
    out.push_str(&text[authority_start + at + 1..]);
    out
}

fn match_scheme(lower: &str, bytes: &[u8], cursor: usize) -> Option<usize> {
    let starts_word = cursor == 0 || !is_word_byte(bytes[cursor - 1]);
    if !starts_word {
        return None;
    }
    CREDENTIAL_SCHEMES.iter().find_map(|scheme| {
        let end = cursor.checked_add(scheme.len())?;
        if end > lower.len() || lower.as_bytes().get(cursor..end)? != scheme.as_bytes() {
            return None;
        }
        bytes
            .get(end)
            .copied()
            .filter(u8::is_ascii_whitespace)
            .map(|_| end)
    })
}

fn match_sensitive_param(text: &str, bytes: &[u8], cursor: usize) -> Option<usize> {
    let at_boundary = cursor == 0
        || matches!(
            bytes[cursor - 1],
            b'&' | b'?' | b';' | b' ' | b'\n' | b'\t' | b'('
        );
    if !at_boundary {
        return None;
    }
    SENSITIVE_PARAMS.iter().find_map(|param| {
        let end = cursor.checked_add(param.len())?;
        if !text.get(cursor..end)?.eq_ignore_ascii_case(param) {
            return None;
        }
        (bytes.get(end) == Some(&b'=')).then_some(end + 1)
    })
}

fn param_value_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| matches!(byte, b'&' | b'#' | b' ' | b'\n' | b'\t' | b'"' | b'\''))
        .map_or(bytes.len(), |offset| start + offset)
}

fn skip_whitespace(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while bytes.get(index).is_some_and(u8::is_ascii_whitespace) && bytes[index] != b'\n' {
        index += 1;
    }
    index
}

fn token_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| {
            matches!(
                byte,
                b' ' | b'\n' | b'\t' | b',' | b';' | b'"' | b'\'' | b')'
            )
        })
        .map_or(bytes.len(), |offset| start + offset)
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-' || byte >= 0x80
}

#[cfg(test)]
#[path = "redact_tests.rs"]
mod tests;
