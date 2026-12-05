use super::parse;
use crate::backend::infrastructure::system_browser::cookie::CookieSameSite;
use chrono::{TimeZone, Utc};

#[test]
fn parses_a_json_array_with_full_attributes() {
    let input = r#"[
      {
        "name": "session",
        "value": "abc",
        "domain": ".chatgpt.com",
        "path": "/backend",
        "secure": true,
        "httpOnly": true,
        "sameSite": "strict",
        "expirationDate": 1800000000.5
      }
    ]"#;

    let cookies = parse(input, "").expect("cookies");
    assert_eq!(cookies.len(), 1);

    let cookie = &cookies[0];
    assert_eq!(cookie.name(), "session");
    assert_eq!(cookie.value(), "abc");
    assert_eq!(cookie.domain(), "chatgpt.com");
    assert_eq!(cookie.path(), "/backend");
    assert!(cookie.secure());
    assert!(cookie.http_only());
    assert_eq!(cookie.same_site(), CookieSameSite::Strict);
    assert!(!cookie.host_only());
    assert_eq!(
        cookie.expires_at(),
        Utc.timestamp_opt(1_800_000_000, 0).single()
    );
}

#[test]
fn accepts_the_wrapped_cookies_object() {
    let input = r#"{"cookies":[{"name":"a","value":"1","domain":"chatgpt.com"}]}"#;
    let cookies = parse(input, "").expect("cookies");
    assert_eq!(cookies.len(), 1);
    assert!(cookies[0].host_only());
}

#[test]
fn missing_domain_falls_back_to_the_target_site() {
    let input = r#"[{"name":"a","value":"1"}]"#;
    let cookies = parse(input, "chatgpt.com").expect("cookies");
    assert_eq!(cookies[0].domain(), "chatgpt.com");
    assert!(cookies[0].host_only());
    assert_eq!(cookies[0].path(), "/");
}

#[test]
fn missing_domain_without_a_fallback_is_a_structured_error() {
    let error = parse(r#"[{"name":"a","value":"1"}]"#, "").expect_err("error");
    assert_eq!(error.code(), "manual_domain_missing");
}

#[test]
fn snake_case_aliases_are_accepted() {
    let input = r#"[
      {"name":"a","value":"1","domain":"chatgpt.com","http_only":true,"same_site":"lax"}
    ]"#;
    let cookies = parse(input, "").expect("cookies");
    assert!(cookies[0].http_only());
    assert_eq!(cookies[0].same_site(), CookieSameSite::Lax);
}

#[test]
fn expires_accepts_rfc3339_text() {
    let input = r#"[
      {"name":"a","value":"1","domain":"chatgpt.com","expires":"2030-01-01T00:00:00Z"}
    ]"#;
    let cookies = parse(input, "").expect("cookies");
    assert_eq!(
        cookies[0].expires_at(),
        Utc.timestamp_opt(1_893_456_000, 0).single()
    );
}

#[test]
fn unknown_same_site_values_degrade_to_unspecified() {
    let input = r#"[{"name":"a","value":"1","domain":"chatgpt.com","sameSite":"bogus"}]"#;
    let cookies = parse(input, "").expect("cookies");
    assert_eq!(cookies[0].same_site(), CookieSameSite::Unspecified);
}

#[test]
fn numeric_values_are_coerced_to_text() {
    let input = r#"[{"name":"count","value":42,"domain":"chatgpt.com"}]"#;
    let cookies = parse(input, "").expect("cookies");
    assert_eq!(cookies[0].value(), "42");
}

#[test]
fn invalid_json_reports_position_without_echoing_contents() {
    let error = parse(
        r#"[{"name":"session","value":"secret-value""#,
        "chatgpt.com",
    )
    .expect_err("error");

    assert_eq!(error.code(), "manual_json_invalid");
    let message = error.to_string();
    assert!(message.contains("line"));
    assert!(!message.contains("secret-value"));
}

#[test]
fn non_array_shapes_are_rejected() {
    let error = parse(r#"{"name":"a"}"#, "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_json_invalid");

    let error = parse("42", "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_json_invalid");
}

#[test]
fn entries_without_a_name_are_rejected() {
    let error = parse(r#"[{"value":"1","domain":"chatgpt.com"}]"#, "").expect_err("error");
    assert_eq!(error.code(), "manual_cookie_invalid");
}

#[test]
fn oversized_arrays_are_rejected() {
    let entries: Vec<String> = (0..1100)
        .map(|index| format!(r#"{{"name":"c{index}","value":"1","domain":"chatgpt.com"}}"#))
        .collect();
    let input = format!("[{}]", entries.join(","));

    let error = parse(&input, "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_json_invalid");
}

#[test]
fn non_positive_expiry_is_treated_as_a_session_cookie() {
    let input = r#"[{"name":"a","value":"1","domain":"chatgpt.com","expirationDate":0}]"#;
    let cookies = parse(input, "").expect("cookies");
    assert!(cookies[0].is_session());
}

#[test]
fn cookie_domains_must_belong_to_the_target_site() {
    let input = r#"[{"name":"a","value":"1","domain":"evil.example"}]"#;
    let error = parse(input, "chatgpt.com").expect_err("error");

    assert_eq!(error.code(), "manual_cookie_invalid");
    assert!(!error.to_string().contains("evil.example"));
}

#[test]
fn subdomains_of_the_target_site_are_accepted() {
    let input = r#"[{"name":"a","value":"1","domain":"chat.openai.com"}]"#;
    let cookies = parse(input, "openai.com").expect("cookies");
    assert_eq!(cookies[0].domain(), "chat.openai.com");
}

#[test]
fn numeric_string_and_millisecond_expiry_are_understood() {
    let seconds = r#"[{"name":"a","value":"1","domain":"chatgpt.com","expires":"1800000000"}]"#;
    assert_eq!(
        parse(seconds, "").expect("cookies")[0].expires_at(),
        Utc.timestamp_opt(1_800_000_000, 0).single()
    );

    let millis = r#"[{"name":"a","value":"1","domain":"chatgpt.com","expires":1800000000000}]"#;
    assert_eq!(
        parse(millis, "").expect("cookies")[0].expires_at(),
        Utc.timestamp_opt(1_800_000_000, 0).single()
    );
}
