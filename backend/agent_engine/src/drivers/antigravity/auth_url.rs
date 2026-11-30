//! Antigravity OAuth authorization URL and callback validation.
//!
//! Both surfaces are untrusted: the authorization URL comes from the agent's stdout, and the
//! pasted redirect can come from a remote device. Validation never performs network I/O.

use agent_contracts::ProviderError;
use url::Url;

/// Authorization redirect style requested from the Antigravity login flow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AntigravityRedirectKind {
    /// Local loopback callback on `127.0.0.1` (browser sign-in on this machine).
    Loopback,
    /// The Antigravity page shows a code that the user pastes back.
    Code,
}

/// Parsed Google authorization URL returned by `agy acp --login` or ACP `authenticate`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityAuthorizationUrl {
    pub authorization_url: String,
    pub redirect_uri: String,
    pub state: String,
}

const MAX_AUTHORIZATION_URL_LENGTH: usize = 16_384;
const MAX_STATE_LENGTH: usize = 512;
const CODE_REDIRECT_URI: &str = "https://antigravity.google/oauth-callback";

fn protocol_error(message: impl Into<String>) -> ProviderError {
    ProviderError::Protocol {
        operation: "antigravity-auth".to_string(),
        message: message.into(),
        retryable: false,
    }
}

fn validation_error(message: impl Into<String>) -> ProviderError {
    ProviderError::Validation {
        message: message.into(),
    }
}

fn single_query_value(url: &Url, name: &str) -> Option<String> {
    let values: Vec<_> = url.query_pairs().filter(|(key, _)| key == name).collect();
    if values.len() == 1 {
        Some(values[0].1.to_string())
    } else {
        None
    }
}

fn valid_loopback_redirect(value: &str) -> Option<u16> {
    let url = Url::parse(value).ok()?;
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let port = url.port()?;
    if port < 1_024 {
        return None;
    }
    // Reject non-canonical spellings such as a leading zero or a trailing `:0`.
    (url.as_str() == format!("http://127.0.0.1:{port}/")).then_some(port)
}

/// Parses and validates the Google authorization URL reported by the runtime.
pub fn parse_authorization_url(
    authorization_url: &str,
    kind: AntigravityRedirectKind,
) -> Result<AntigravityAuthorizationUrl, ProviderError> {
    let invalid = || protocol_error("Antigravity returned an invalid Google sign-in URL.");
    if authorization_url.len() > MAX_AUTHORIZATION_URL_LENGTH
        || authorization_url.chars().any(char::is_whitespace)
    {
        return Err(invalid());
    }
    let url = Url::parse(authorization_url).map_err(|_| invalid())?;
    if url.scheme() != "https"
        || url.host_str() != Some("accounts.google.com")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    let expected_path = match kind {
        AntigravityRedirectKind::Loopback => "/o/oauth2/v2/auth",
        AntigravityRedirectKind::Code => "/o/oauth2/auth",
    };
    if url.path() != expected_path
        || single_query_value(&url, "response_type").as_deref() != Some("code")
    {
        return Err(invalid());
    }
    let state = single_query_value(&url, "state").ok_or_else(invalid)?;
    if state.is_empty() || state.len() > MAX_STATE_LENGTH || state.chars().any(char::is_whitespace)
    {
        return Err(invalid());
    }
    let redirect_uri = single_query_value(&url, "redirect_uri").ok_or_else(invalid)?;
    match kind {
        AntigravityRedirectKind::Loopback => {
            if valid_loopback_redirect(&redirect_uri).is_none() {
                return Err(invalid());
            }
        }
        AntigravityRedirectKind::Code => {
            if redirect_uri != CODE_REDIRECT_URI {
                return Err(invalid());
            }
        }
    }
    Ok(AntigravityAuthorizationUrl {
        authorization_url: authorization_url.to_string(),
        redirect_uri,
        state,
    })
}

/// Validates a pasted redirect URL against the pending authorization request.
pub fn validate_callback_url(
    pending: &AntigravityAuthorizationUrl,
    callback_url: &str,
) -> Result<Url, ProviderError> {
    let invalid = |message: &str| validation_error(message);
    if callback_url.len() > MAX_AUTHORIZATION_URL_LENGTH {
        return Err(invalid("The sign-in response URL is too long."));
    }
    let callback = Url::parse(callback_url)
        .map_err(|_| invalid("Paste the complete redirect URL from the Google sign-in page."))?;
    let expected = Url::parse(&pending.redirect_uri)
        .map_err(|_| invalid("This redirect URL does not belong to the current sign-in."))?;
    if callback.scheme() != "http"
        || callback.host_str() != Some("127.0.0.1")
        || callback.port_or_known_default() != expected.port_or_known_default()
        || callback.path() != expected.path()
        || !callback.username().is_empty()
        || callback.password().is_some()
        || callback.fragment().is_some()
    {
        return Err(invalid(
            "This redirect URL does not belong to the current sign-in.",
        ));
    }
    if single_query_value(&callback, "state").as_deref() != Some(pending.state.as_str()) {
        return Err(invalid(
            "This redirect URL does not belong to the current sign-in.",
        ));
    }
    let codes: Vec<_> = callback
        .query_pairs()
        .filter(|(key, _)| key == "code")
        .map(|(_, value)| value.to_string())
        .collect();
    let errors: Vec<_> = callback
        .query_pairs()
        .filter(|(key, _)| key == "error")
        .map(|(_, value)| value.to_string())
        .collect();
    let valid_response = (codes.len() == 1 && !codes[0].is_empty() && errors.is_empty())
        || (errors.len() == 1 && !errors[0].is_empty() && codes.is_empty());
    if !valid_response {
        return Err(invalid(
            "The redirect URL must contain one Google sign-in response.",
        ));
    }
    let issuers: Vec<_> = callback
        .query_pairs()
        .filter(|(key, _)| key == "iss")
        .map(|(_, value)| value.to_string())
        .collect();
    if issuers.len() > 1
        || issuers
            .first()
            .is_some_and(|iss| iss != "https://accounts.google.com")
    {
        return Err(invalid(
            "The redirect URL is not a Google sign-in response.",
        ));
    }
    Ok(callback)
}

fn is_plain_login_code(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 2_048
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '/' | '~' | '-'))
}

/// Accepts the code shown by the Antigravity page, or that page's complete redirect URL.
///
/// Returns `None` for anything else, including values containing line breaks.
pub fn login_response(pending: &AntigravityAuthorizationUrl, response: &str) -> Option<String> {
    let value = response.trim();
    if is_plain_login_code(value) {
        return Some(value.to_string());
    }
    if value.len() > MAX_AUTHORIZATION_URL_LENGTH || value.chars().any(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(value).ok()?;
    let expected = Url::parse(&pending.redirect_uri).ok()?;
    if format!("{}{}", url.origin().ascii_serialization(), url.path())
        != format!(
            "{}{}",
            expected.origin().ascii_serialization(),
            expected.path()
        )
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    if single_query_value(&url, "state").as_deref() != Some(pending.state.as_str()) {
        return None;
    }
    match single_query_value(&url, "code") {
        Some(code) if !code.is_empty() => Some(value.to_string()),
        _ => None,
    }
}

#[cfg(test)]
#[path = "auth_url_tests.rs"]
mod tests;
