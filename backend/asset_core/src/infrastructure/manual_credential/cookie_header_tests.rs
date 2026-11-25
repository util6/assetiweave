use super::{parse, parse_pairs};

#[test]
fn parses_a_plain_cookie_header_into_host_only_cookies() {
    let cookies = parse("a=1; b=2; c=3", "chatgpt.com").expect("cookies");
    assert_eq!(cookies.len(), 3);
    assert_eq!(cookies[0].name(), "a");
    assert_eq!(cookies[0].value(), "1");
    assert_eq!(cookies[0].domain(), "chatgpt.com");
    assert_eq!(cookies[0].path(), "/");
    assert!(cookies[0].host_only());
    assert!(!cookies[0].secure());
}

#[test]
fn tolerates_the_cookie_header_name_prefix() {
    let cookies = parse("Cookie: session=abc; other=def", "chatgpt.com").expect("cookies");
    assert_eq!(cookies.len(), 2);
    assert_eq!(cookies[0].name(), "session");
}

#[test]
fn trims_whitespace_and_unwraps_quoted_values() {
    let pairs = parse_pairs("  a = \"1\" ;  b = '2'  ").expect("pairs");
    assert_eq!(
        pairs,
        vec![
            ("a".to_string(), "1".to_string()),
            ("b".to_string(), "2".to_string())
        ]
    );
}

#[test]
fn values_may_contain_equals_signs() {
    let pairs = parse_pairs("token=abc==; padding=x=y=z").expect("pairs");
    assert_eq!(pairs[0].1, "abc==");
    assert_eq!(pairs[1].1, "x=y=z");
}

#[test]
fn empty_segments_are_ignored() {
    let pairs = parse_pairs("a=1;;; b=2; ").expect("pairs");
    assert_eq!(pairs.len(), 2);
}

#[test]
fn missing_equals_sign_is_reported_without_echoing_input() {
    let error = parse_pairs("a=1; broken; c=3").expect_err("error");
    assert_eq!(error.code(), "manual_cookie_header_invalid");
    assert!(!error.to_string().contains("broken"));
}

#[test]
fn empty_name_is_rejected() {
    let error = parse_pairs("=value").expect_err("error");
    assert_eq!(error.code(), "manual_cookie_header_invalid");
}

#[test]
fn multi_line_input_is_rejected_instead_of_guessing() {
    let error = parse_pairs("a=1\r\nUser-Agent: browser").expect_err("error");
    assert_eq!(error.code(), "manual_cookie_header_invalid");
}

#[test]
fn empty_input_yields_no_cookies() {
    let error = parse("   ", "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_no_cookies_found");
}

#[test]
fn missing_target_domain_is_a_structured_error() {
    let error = parse("a=1", "   ").expect_err("error");
    assert_eq!(error.code(), "manual_domain_missing");
}

#[test]
fn invalid_cookie_names_surface_as_cookie_errors() {
    let error = parse("bad name=1", "chatgpt.com").expect_err("error");
    assert_eq!(error.code(), "manual_cookie_invalid");
    assert!(!error.to_string().contains("bad name"));
}

#[test]
fn multibyte_input_never_panics_on_prefix_detection() {
    // 曾在前缀比较处按字节切片而 panic；现在必须正常解析（多字节字符不参与前缀判定）。
    let cookies = parse("aaaaaaé=1; é=2", "chatgpt.com").expect("cookies");
    assert_eq!(cookies.len(), 2);
    assert_eq!(cookies[0].name(), "aaaaaaé");
    assert!(!cookies[0].secure());
}
