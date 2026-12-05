use super::*;

fn loopback_url(state: &str, redirect: &str) -> String {
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").expect("base");
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("response_type", "code");
        query.append_pair("state", state);
        query.append_pair("redirect_uri", redirect);
        query.append_pair("client_id", "client");
    }
    url.to_string()
}

fn code_url(state: &str) -> String {
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/auth").expect("base");
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("response_type", "code");
        query.append_pair("state", state);
        query.append_pair("redirect_uri", CODE_REDIRECT_URI);
    }
    url.to_string()
}

fn pending() -> AntigravityAuthorizationUrl {
    parse_authorization_url(
        &loopback_url("state-1", "http://127.0.0.1:53000/"),
        AntigravityRedirectKind::Loopback,
    )
    .expect("pending")
}

#[test]
fn loopback_authorization_url_is_parsed_strictly() {
    let parsed = pending();
    assert_eq!(parsed.state, "state-1");
    assert_eq!(parsed.redirect_uri, "http://127.0.0.1:53000/");
    assert!(parsed.authorization_url.contains("accounts.google.com"));
}

#[test]
fn code_login_authorization_url_uses_the_antigravity_redirect() {
    let parsed = parse_authorization_url(&code_url("state-2"), AntigravityRedirectKind::Code)
        .expect("code url");
    assert_eq!(parsed.redirect_uri, CODE_REDIRECT_URI);
}

#[test]
fn malformed_authorization_urls_are_rejected() {
    for url in [
        String::new(),
        "https://evil.example/o/oauth2/v2/auth?response_type=code&state=s&redirect_uri=http%3A%2F%2F127.0.0.1%3A53000%2F".to_string(),
        loopback_url("", "http://127.0.0.1:53000/"),
        loopback_url("state", "http://127.0.0.1:80/"),
        loopback_url("state", "https://127.0.0.1:53000/"),
        loopback_url("state", "http://127.0.0.1:53000/other"),
        format!("{} ", loopback_url("state", "http://127.0.0.1:53000/")),
    ] {
        let error = parse_authorization_url(&url, AntigravityRedirectKind::Loopback)
            .expect_err("rejects malformed url");
        assert!(matches!(error, ProviderError::Protocol { .. }));
    }
}

#[test]
fn loopback_and_code_authorization_urls_are_not_interchangeable() {
    let url = loopback_url("state", CODE_REDIRECT_URI);
    parse_authorization_url(&url, AntigravityRedirectKind::Code)
        .expect_err("loopback path cannot be code login");
    let url = code_url("state");
    parse_authorization_url(&url, AntigravityRedirectKind::Loopback)
        .expect_err("code path cannot be loopback");
}

#[test]
fn callback_url_must_match_origin_state_and_one_response() {
    let pending = pending();
    assert!(validate_callback_url(
        &pending,
        "http://127.0.0.1:53000/?state=state-1&code=abc&iss=https%3A%2F%2Faccounts.google.com"
    )
    .is_ok());
    assert!(validate_callback_url(
        &pending,
        "http://127.0.0.1:53000/?state=state-1&error=access_denied"
    )
    .is_ok());

    for invalid in [
        "http://127.0.0.1:53001/?state=state-1&code=abc",
        "http://127.0.0.1:53000/other?state=state-1&code=abc",
        "http://127.0.0.1:53000/?state=wrong&code=abc",
        "http://127.0.0.1:53000/?state=state-1",
        "http://127.0.0.1:53000/?state=state-1&code=abc&code=def",
        "http://127.0.0.1:53000/?state=state-1&code=abc&iss=https%3A%2F%2Fevil.example",
        "https://127.0.0.1:53000/?state=state-1&code=abc",
        "not a url",
    ] {
        validate_callback_url(&pending, invalid)
            .expect_err("rejects a callback that is not this sign-in");
    }
}

#[test]
fn pasted_code_or_matching_redirect_completes_the_login() {
    let pending = pending();
    assert_eq!(
        login_response(&pending, " 4/abc-DEF_ghi.jkl~mno "),
        Some("4/abc-DEF_ghi.jkl~mno".to_string())
    );
    let redirect = "http://127.0.0.1:53000/?state=state-1&code=4%2Fabc";
    assert_eq!(
        login_response(&pending, redirect),
        Some(redirect.to_string())
    );
    assert_eq!(login_response(&pending, "two\nlines"), None);
    assert_eq!(
        login_response(&pending, "http://127.0.0.1:53000/?state=other&code=4%2Fabc"),
        None
    );
    assert_eq!(
        login_response(
            &pending,
            "http://127.0.0.1:53001/?state=state-1&code=4%2Fabc"
        ),
        None
    );
}
