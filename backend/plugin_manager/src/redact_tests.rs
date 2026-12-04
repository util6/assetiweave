use super::*;

const CANARY: &str = "sk-live-CANARY-9f3a";

#[test]
fn drops_authorization_header_values() {
    let raw = format!("request failed\nAuthorization: Bearer {CANARY}\nretrying");
    let redacted = redact(&raw);

    assert!(!redacted.contains(CANARY), "leaked token: {redacted}");
    assert!(!redacted.contains("Bearer"), "leaked scheme: {redacted}");
    assert!(redacted.contains("request failed"));
    assert!(redacted.contains("retrying"));
}

#[test]
fn drops_api_key_and_cookie_headers() {
    for header in [
        "X-Api-Key",
        "x-api-key",
        "Cookie",
        "Set-Cookie",
        "Proxy-Authorization",
        "X-Auth-Token",
    ] {
        let raw = format!("{header}: {CANARY}");
        let redacted = redact(&raw);
        assert!(!redacted.contains(CANARY), "`{header}` leaked: {redacted}");
    }
}

#[test]
fn drops_bare_credential_schemes() {
    for raw in [
        format!("GET /index.json with Bearer {CANARY} denied"),
        format!("basic {CANARY}"),
        format!("TOKEN {CANARY}"),
        format!("Bearer {CANARY}"),
    ] {
        let redacted = redact(&raw);
        assert!(!redacted.contains(CANARY), "leaked in `{raw}`: {redacted}");
    }
}

#[test]
fn only_matches_schemes_on_a_word_boundary() {
    // A scheme buried inside a longer word, or a scheme with nothing after it,
    // is plain text.
    assert_eq!(redact("basically fine"), "basically fine");
    assert_eq!(redact("Bearer"), "Bearer");
    assert_eq!(redact("tokenizer=1"), "tokenizer=1");
    assert_eq!(redact("X-Bearer-Token: abc"), "X-Bearer-Token: abc");
}

#[test]
fn over_redaction_is_preferred_to_leakage() {
    // Fail-closed: `basic authentication failed` loses its second word rather
    // than risk that word being a credential.
    assert_eq!(
        redact("basic authentication failed"),
        "basic [redacted] failed"
    );
}

#[test]
fn drops_credentials_from_url_userinfo() {
    let redacted = redact(&format!("https://user:{CANARY}@registry.test/index.json"));

    assert!(!redacted.contains(CANARY), "leaked userinfo: {redacted}");
    assert!(!redacted.contains("user:"), "leaked user: {redacted}");
    assert!(redacted.contains("registry.test/index.json"));
    assert!(redacted.starts_with("https://"));
}

#[test]
fn drops_secret_query_and_form_parameters() {
    for raw in [
        format!("https://registry.test/index.json?token={CANARY}&page=2"),
        format!("https://registry.test/index.json?access_token={CANARY}"),
        format!("https://registry.test/index.json?api_key={CANARY}&x=1"),
        format!("body=1&password={CANARY}"),
        format!("sig={CANARY}"),
    ] {
        let redacted = redact(&raw);
        assert!(!redacted.contains(CANARY), "leaked in `{raw}`: {redacted}");
    }
    assert_eq!(
        redact("https://registry.test/index.json?token=abc&page=2"),
        "https://registry.test/index.json?token=[redacted]&page=2"
    );
}

#[test]
fn keeps_ordinary_query_parameters() {
    assert_eq!(
        redact("https://registry.test/index.json?channel=stable&page=2"),
        "https://registry.test/index.json?channel=stable&page=2"
    );
    assert_eq!(
        redact("status=500 reason=timeout"),
        "status=500 reason=timeout"
    );
}

#[test]
fn redaction_is_idempotent() {
    let raw =
        format!("Authorization: Bearer {CANARY}\nhttps://u:{CANARY}@h.test/i.json?token={CANARY}");
    let once = redact(&raw);
    assert_eq!(redact(&once), once);
}

#[test]
fn redacted_message_replaces_the_whole_detail() {
    let message = Redacted::new(format!("Authorization: Bearer {CANARY}"));
    let rendered = message.to_string();

    assert!(!rendered.contains(CANARY));
    assert_eq!(message.as_str(), rendered);
    assert!(
        !format!("{message:?}").contains(CANARY),
        "Debug must not leak"
    );
}

#[test]
fn redacted_constructors_cover_display_and_into() {
    let from_str = Redacted::new(format!("Bearer {CANARY}"));
    assert!(!from_str.to_string().contains(CANARY));
    assert!(!String::from(from_str).contains(CANARY));
}
