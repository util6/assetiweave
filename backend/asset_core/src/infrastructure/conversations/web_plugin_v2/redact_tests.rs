use super::*;
use crate::backend::domain::{
    AccountAuthType, AccountCredentialSnapshot, CredentialCookie, CredentialCookieJar,
};

#[test]
fn redacts_http_headers_tokens_query_params_and_known_credentials() {
    let mut creds = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    creds.cookie_jar = Some(CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: "cf_clearance".to_string(),
            value: "cf-raw-secret-12345".to_string(),
            domain: "chatgpt.com".to_string(),
            path: Some("/".to_string()),
            expires_at: None,
            http_only: true,
            secure: true,
            same_site: Some("Lax".to_string()),
        }],
    });
    creds.extension = Some(serde_json::json!({ "accessToken": "ext-jwt-secret-999" }));

    let raw = concat!(
        "request failed:\n",
        "Cookie: __Host-session=abc123; sid=xyz789\n",
        "Set-Cookie: __Secure-next-auth=hello-world; HttpOnly\n",
        "Authorization: Bearer super-secret-bearer-token\n",
        "url=https://chatgpt.com/api?token=query-secret&ok=1\n",
        "body={\"accessToken\":\"json-jwt-secret\",\"status\":\"err\"}\n",
        "leaked cf-raw-secret-12345 and ext-jwt-secret-999"
    );

    let sanitized = sanitize_plugin_error_text(raw, Some(&creds));
    assert!(!sanitized.contains("abc123"));
    assert!(!sanitized.contains("xyz789"));
    assert!(!sanitized.contains("hello-world"));
    assert!(!sanitized.contains("super-secret-bearer-token"));
    assert!(!sanitized.contains("query-secret"));
    assert!(!sanitized.contains("json-jwt-secret"));
    assert!(!sanitized.contains("cf-raw-secret-12345"));
    assert!(!sanitized.contains("ext-jwt-secret-999"));
    assert!(sanitized.contains("ok=1"));
    assert!(sanitized.contains("[REDACTED]"));
}

#[test]
fn redaction_preserves_benign_messages_caps_length_and_is_idempotent() {
    let benign = "Cloudflare Turnstile challenge required";
    assert_eq!(sanitize_plugin_error_message(benign), benign);

    let long = format!("error: {} Cookie: session=secret-val", "x".repeat(800));
    let once = sanitize_plugin_error_message(&long);
    assert!(once.chars().count() <= 512);
    assert!(once.ends_with("... [truncated]"));
    assert!(!once.contains("secret-val"));

    let twice = sanitize_plugin_error_message(&once);
    assert_eq!(twice, once);
}
