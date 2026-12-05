use super::{
    detect_format, parse_manual_credential, ManualCredentialFormat, MAX_MANUAL_INPUT_BYTES,
};

#[test]
fn detects_the_three_supported_formats() {
    assert_eq!(
        detect_format("curl 'https://chatgpt.com/' -H 'cookie: a=1'"),
        Some(ManualCredentialFormat::Curl)
    );
    assert_eq!(
        detect_format("[{\"name\":\"a\",\"value\":\"1\"}]"),
        Some(ManualCredentialFormat::Json)
    );
    assert_eq!(
        detect_format("{\"cookies\":[]}"),
        Some(ManualCredentialFormat::Json)
    );
    assert_eq!(
        detect_format("session=abc; other=def"),
        Some(ManualCredentialFormat::CookieHeader)
    );
    assert_eq!(detect_format("definitely not credentials"), None);
}

#[test]
fn format_slugs_round_trip() {
    for format in [
        ManualCredentialFormat::Curl,
        ManualCredentialFormat::CookieHeader,
        ManualCredentialFormat::Json,
    ] {
        assert_eq!(ManualCredentialFormat::parse(format.as_str()), Some(format));
    }
    assert_eq!(
        ManualCredentialFormat::parse("cookie_header"),
        Some(ManualCredentialFormat::CookieHeader)
    );
    assert_eq!(ManualCredentialFormat::parse("saml"), None);
}

#[test]
fn parses_a_cookie_header_end_to_end() {
    let credential = parse_manual_credential("Cookie: session=abc; other=def", None, "chatgpt.com")
        .expect("credential");

    assert_eq!(credential.format(), ManualCredentialFormat::CookieHeader);
    assert_eq!(credential.cookie_count(), 2);
    assert_eq!(credential.request_host(), None);
    assert!(credential
        .cookies()
        .get("session")
        .is_some_and(|cookie| cookie.value() == "abc"));
}

#[test]
fn parses_a_curl_command_end_to_end() {
    let input = "curl 'https://chatgpt.com/' -H 'cookie: session=abc' -H 'user-agent: UA/1'";
    let credential = parse_manual_credential(input, None, "").expect("credential");

    assert_eq!(credential.format(), ManualCredentialFormat::Curl);
    assert_eq!(credential.request_host(), Some("chatgpt.com"));
    assert_eq!(credential.user_agent(), Some("UA/1"));
    assert_eq!(credential.cookie_count(), 1);
}

#[test]
fn parses_json_end_to_end_and_merges_duplicate_names() {
    let input = r#"[
      {"name":"a","value":"first","domain":"chatgpt.com"},
      {"name":"a","value":"second","domain":"chatgpt.com"}
    ]"#;
    let credential = parse_manual_credential(input, None, "").expect("credential");

    assert_eq!(credential.cookie_count(), 1);
    assert_eq!(
        credential.cookies().get("a").map(|cookie| cookie.value()),
        Some("second")
    );
}

#[test]
fn host_prefixed_cookies_gain_constraints_after_parsing() {
    let credential =
        parse_manual_credential("__Host-sid=abc", None, "chatgpt.com").expect("credential");

    let cookie = credential.cookies().get("__Host-sid").expect("cookie");
    assert!(cookie.secure());
    assert!(cookie.host_only());
    assert_eq!(cookie.path(), "/");
}

#[test]
fn explicit_format_overrides_detection() {
    let error = parse_manual_credential(
        "not-a-cookie-pair",
        Some(ManualCredentialFormat::CookieHeader),
        "chatgpt.com",
    )
    .expect_err("error");

    assert_eq!(error.code(), "manual_cookie_header_invalid");
}

#[test]
fn unrecognized_input_requires_an_explicit_format() {
    let error = parse_manual_credential("plain sentence", None, "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_format_unrecognized");
}

#[test]
fn empty_and_oversized_inputs_are_rejected_early() {
    let error = parse_manual_credential("   \n ", None, "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_input_empty");

    let oversized = format!("a={}", "x".repeat(MAX_MANUAL_INPUT_BYTES));
    let error = parse_manual_credential(&oversized, None, "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_input_too_large");
}

#[test]
fn empty_json_array_yields_no_cookies() {
    let error = parse_manual_credential("[]", None, "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_no_cookies_found");
}

#[test]
fn credential_debug_output_never_exposes_values() {
    let credential = parse_manual_credential(
        "curl 'https://chatgpt.com/' -H 'cookie: session=top-secret-token'",
        None,
        "",
    )
    .expect("credential");

    let rendered = format!("{credential:?}");
    assert!(!rendered.contains("top-secret-token"));
    assert!(rendered.contains("session"));
    assert!(rendered.contains("chatgpt.com"));
}

#[test]
fn into_cookies_returns_the_standardized_jar() {
    let credential = parse_manual_credential("a=1; b=2", None, "chatgpt.com").expect("credential");
    let jar = credential.into_cookies();
    assert_eq!(jar.len(), 2);
}

#[test]
fn detects_curl_commands_pasted_with_a_shell_prompt() {
    assert_eq!(
        detect_format("$ curl 'https://chatgpt.com/' -H 'cookie: a=1'"),
        Some(ManualCredentialFormat::Curl)
    );
    let credential =
        parse_manual_credential("$ curl 'https://chatgpt.com/' -H 'cookie: a=1'", None, "")
            .expect("credential");
    assert_eq!(credential.format(), ManualCredentialFormat::Curl);
}
