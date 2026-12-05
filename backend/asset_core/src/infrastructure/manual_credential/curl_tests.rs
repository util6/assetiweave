use super::{parse, tokenize};

const DEVTOOLS_COMMAND: &str = r#"curl 'https://chatgpt.com/backend-api/me' \
  -H 'accept: */*' \
  -H 'cookie: __Secure-next-auth.session-token=abc123; other=def' \
  -H 'user-agent: Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)' \
  --compressed"#;

#[test]
fn parses_a_devtools_single_quoted_command() {
    let parsed = parse(DEVTOOLS_COMMAND, "").expect("parsed");

    assert_eq!(parsed.cookies.len(), 2);
    assert_eq!(parsed.request_host.as_deref(), Some("chatgpt.com"));
    assert_eq!(
        parsed.user_agent.as_deref(),
        Some("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")
    );
    assert_eq!(parsed.cookies[0].name(), "__Secure-next-auth.session-token");
    assert_eq!(parsed.cookies[0].value(), "abc123");
    assert_eq!(parsed.cookies[0].domain(), "chatgpt.com");
}

#[test]
fn parses_double_quoted_commands_with_escaped_quotes() {
    let command =
        r#"curl "https://gemini.google.com/app" -H "cookie: a=1; b=2" -A "UA/1.0 \"quoted\"""#;
    let parsed = parse(command, "").expect("parsed");

    assert_eq!(parsed.cookies.len(), 2);
    assert_eq!(parsed.request_host.as_deref(), Some("gemini.google.com"));
    assert_eq!(parsed.user_agent.as_deref(), Some("UA/1.0 \"quoted\""));
}

#[test]
fn parses_attached_short_option_values() {
    let parsed = parse("curl -H'cookie: x=1' https://qwen.ai/chat", "").expect("parsed");
    assert_eq!(parsed.cookies.len(), 1);
    assert_eq!(parsed.cookies[0].name(), "x");
    assert_eq!(parsed.request_host.as_deref(), Some("qwen.ai"));
}

#[test]
fn parses_the_dash_b_cookie_variant() {
    let parsed = parse("curl -b 'c=3; d=4' https://chatgpt.com/", "").expect("parsed");
    assert_eq!(parsed.cookies.len(), 2);
    assert_eq!(parsed.cookies[1].name(), "d");
}

#[test]
fn merges_cookie_headers_and_cookie_options() {
    let command = "curl https://chatgpt.com/ -H 'Cookie: a=1' -b 'b=2' --cookie 'c=3'";
    let parsed = parse(command, "").expect("parsed");
    let names: Vec<&str> = parsed.cookies.iter().map(|cookie| cookie.name()).collect();
    assert_eq!(names, ["a", "b", "c"]);
}

#[test]
fn supports_long_options_with_inline_values() {
    let command =
        "curl --url=https://chatgpt.com/ --cookie=session=abc --user-agent=Agent/2.0 --compressed";
    let parsed = parse(command, "").expect("parsed");
    assert_eq!(parsed.cookies[0].value(), "abc");
    assert_eq!(parsed.user_agent.as_deref(), Some("Agent/2.0"));
}

#[test]
fn shell_metacharacters_are_kept_literal_and_never_executed() {
    let marker = std::env::temp_dir().join(format!(
        "assetiweave-curl-injection-{}",
        uuid::Uuid::new_v4()
    ));
    let marker_path = marker.to_string_lossy().to_string();
    let command = format!(
        "curl 'https://chatgpt.com/' -H 'cookie: a=$(touch {marker_path}); b=`echo hi`; c=x|y; d=1>2'"
    );

    let parsed = parse(&command, "").expect("parsed");
    let value_a = parsed
        .cookies
        .iter()
        .find(|cookie| cookie.name() == "a")
        .expect("cookie a")
        .value()
        .to_string();

    assert_eq!(value_a, format!("$(touch {marker_path})"));
    assert!(!marker.exists(), "command substitution must never run");
    assert_eq!(
        parsed
            .cookies
            .iter()
            .find(|cookie| cookie.name() == "b")
            .map(|cookie| cookie.value()),
        Some("`echo hi`")
    );
    assert_eq!(
        parsed
            .cookies
            .iter()
            .find(|cookie| cookie.name() == "c")
            .map(|cookie| cookie.value()),
        Some("x|y")
    );
}

#[test]
fn falls_back_to_the_default_domain_when_the_url_is_absent() {
    let parsed = parse("curl -H 'cookie: a=1'", "chatgpt.com").expect("parsed");
    assert_eq!(parsed.request_host.as_deref(), Some("chatgpt.com"));
    assert_eq!(parsed.cookies[0].domain(), "chatgpt.com");
}

#[test]
fn missing_url_and_default_domain_is_a_structured_error() {
    let error = parse("curl -H 'cookie: a=1'", " ").expect_err("error");
    assert_eq!(error.code(), "manual_domain_missing");
}

#[test]
fn cookie_file_references_are_rejected() {
    let error = parse("curl https://chatgpt.com/ -b @cookies.txt", "").expect_err("error");
    assert_eq!(error.code(), "manual_curl_option_unsupported");
}

#[test]
fn non_curl_input_is_rejected() {
    let error = parse("wget https://chatgpt.com/ -H 'cookie: a=1'", "").expect_err("error");
    assert_eq!(error.code(), "manual_curl_invalid");
}

#[test]
fn unbalanced_quotes_are_rejected() {
    let error = parse("curl 'https://chatgpt.com/ -H 'cookie: a=1'", "").expect_err("error");
    assert_eq!(error.code(), "manual_curl_invalid");

    let error = parse("curl \"https://chatgpt.com/", "").expect_err("error");
    assert_eq!(error.code(), "manual_curl_invalid");
}

#[test]
fn option_without_a_value_is_reported() {
    let error = parse("curl https://chatgpt.com/ -H", "").expect_err("error");
    assert_eq!(error.code(), "manual_curl_invalid");
}

#[test]
fn command_without_cookies_yields_no_cookies() {
    let error = parse("curl https://chatgpt.com/ -H 'accept: */*'", "").expect_err("error");
    assert_eq!(error.code(), "manual_no_cookies_found");
}

#[test]
fn tokenizer_handles_quotes_escapes_and_continuations() {
    let tokens = tokenize("curl \\\n  'a b' \"c d\" 'e\\\\f'").expect("tokens");
    assert_eq!(tokens, ["curl", "a b", "c d", "e\\\\f"]);
}

#[test]
fn windows_curl_executable_is_accepted() {
    let parsed = parse(r"curl.exe 'https://chatgpt.com/' -H 'cookie: a=1'", "").expect("parsed");
    assert_eq!(parsed.cookies.len(), 1);
}

#[test]
fn accepts_a_shell_prompt_prefix() {
    let parsed = parse("$ curl 'https://chatgpt.com/' -H 'cookie: a=1'", "").expect("parsed");
    assert_eq!(parsed.cookies.len(), 1);
    assert_eq!(parsed.request_host.as_deref(), Some("chatgpt.com"));
}

#[test]
fn unknown_options_with_values_do_not_hijack_the_target_url() {
    let command =
        "curl 'https://chatgpt.com/' -H 'cookie: a=1' --proxy http://proxy.local:8080 --retry 3";
    let parsed = parse(command, "").expect("parsed");

    assert_eq!(parsed.request_host.as_deref(), Some("chatgpt.com"));
    assert_eq!(parsed.cookies[0].domain(), "chatgpt.com");
}

#[test]
fn non_ascii_short_options_do_not_panic() {
    let error = parse("curl https://chatgpt.com/ -é 'cookie: a=1'", "").expect_err("error");
    assert_eq!(error.code(), "manual_no_cookies_found");
}
