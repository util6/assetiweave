use super::{BrowserCookie, CookieJar, CookieSameSite};
use chrono::{TimeZone, Utc};

fn cookie(name: &str, value: &str) -> BrowserCookie {
    BrowserCookie::new(name, value, "chatgpt.com", "/").expect("cookie")
}

#[test]
fn cookie_domain_is_normalized_to_lowercase_without_leading_dot() {
    let parsed = BrowserCookie::new("sid", "v", ".ChatGPT.COM.", "/").expect("cookie");
    assert_eq!(parsed.domain(), "chatgpt.com");
    assert!(!parsed.host_only());
}

#[test]
fn cookie_name_and_value_validation_rejects_reserved_characters() {
    for name in ["", "a b", "a=b", "a;b", "a,b", "a\"b", "a\\b"] {
        assert!(
            BrowserCookie::new(name, "v", "chatgpt.com", "/").is_err(),
            "name: {name}"
        );
    }

    assert!(BrowserCookie::new("sid", "line\nbreak", "chatgpt.com", "/").is_err());
    assert!(BrowserCookie::new("sid", "ok=1;", "chatgpt.com", "/").is_ok());
    assert!(BrowserCookie::new("sid", "v".repeat(9000), "chatgpt.com", "/").is_err());
}

#[test]
fn cookie_domain_validation_rejects_paths_ports_and_wildcards() {
    for domain in [
        "",
        "  ",
        "a/b",
        "host:443",
        "*.example.com",
        "a..b",
        "user@host",
    ] {
        assert!(
            BrowserCookie::new("sid", "v", domain, "/").is_err(),
            "domain: {domain}"
        );
    }
}

#[test]
fn cookie_path_defaults_to_root_and_must_be_absolute() {
    let defaulted = BrowserCookie::new("sid", "v", "chatgpt.com", "  ").expect("cookie");
    assert_eq!(defaulted.path(), "/");
    assert!(BrowserCookie::new("sid", "v", "chatgpt.com", "api").is_err());
}

#[test]
fn cookie_same_site_maps_to_chromium_codes() {
    assert_eq!(
        CookieSameSite::from_chromium(-1),
        CookieSameSite::Unspecified
    );
    assert_eq!(
        CookieSameSite::from_chromium(0),
        CookieSameSite::NoRestriction
    );
    assert_eq!(CookieSameSite::from_chromium(1), CookieSameSite::Lax);
    assert_eq!(CookieSameSite::from_chromium(2), CookieSameSite::Strict);
    assert_eq!(
        CookieSameSite::from_chromium(99),
        CookieSameSite::Unspecified
    );

    assert_eq!(CookieSameSite::Lax.as_chromium(), 1);
    assert_eq!(
        CookieSameSite::parse("no_restriction"),
        Some(CookieSameSite::NoRestriction)
    );
    assert_eq!(
        CookieSameSite::parse("STRICT"),
        Some(CookieSameSite::Strict)
    );
    assert_eq!(CookieSameSite::parse("weird"), None);
    assert_eq!(CookieSameSite::NoRestriction.as_str(), "none");
}

#[test]
fn host_prefixed_cookies_gain_secure_and_root_path_constraints() {
    let host_prefixed = BrowserCookie::new("__Host-sid", "v", "example.com", "/api")
        .expect("cookie")
        .enforce_prefix_constraints();
    assert!(host_prefixed.secure());
    assert!(host_prefixed.host_only());
    assert_eq!(host_prefixed.path(), "/");
    assert!(host_prefixed.is_host_prefixed());

    let secure_prefixed = BrowserCookie::new("__Secure-token", "v", "example.com", "/")
        .expect("cookie")
        .enforce_prefix_constraints();
    assert!(secure_prefixed.secure());
    assert!(!secure_prefixed.host_only());

    let plain = cookie("sid", "v").enforce_prefix_constraints();
    assert!(!plain.secure());
    assert!(!plain.host_only());
}

#[test]
fn prefix_detection_is_case_sensitive() {
    let lowercase = BrowserCookie::new("__host-sid", "v", "example.com", "/api")
        .expect("cookie")
        .enforce_prefix_constraints();
    assert!(!lowercase.is_host_prefixed());
    assert!(!lowercase.secure());
    assert_eq!(lowercase.path(), "/api");

    // 多字节名称不会因前缀比较而 panic。
    let multibyte = BrowserCookie::new("abcdefé", "v", "example.com", "/")
        .expect("cookie")
        .enforce_prefix_constraints();
    assert!(!multibyte.is_host_prefixed());
}

#[test]
fn cookie_debug_output_redacts_the_value() {
    let parsed = cookie("session", "super-secret-value");
    let rendered = format!("{parsed:?}");
    assert!(!rendered.contains("super-secret-value"));
    assert!(rendered.contains("session"));
    assert!(rendered.contains("[redacted:"));
}

#[test]
fn session_and_persistent_expiry_are_distinguished() {
    let session = cookie("sid", "v");
    assert!(session.is_session());
    assert!(session.expires_at().is_none());

    let expires = Utc.timestamp_opt(1_800_000_000, 0).single().expect("ts");
    let persistent = cookie("sid", "v").with_expiry(Some(expires));
    assert!(!persistent.is_session());
    assert_eq!(persistent.expires_at(), Some(expires));
}

#[test]
fn jar_deduplicates_by_name_domain_and_path_keeping_the_last_value() {
    let jar = CookieJar::new(vec![
        cookie("sid", "old"),
        cookie("other", "keep"),
        cookie("sid", "new"),
    ]);

    assert_eq!(jar.len(), 2);
    assert_eq!(jar.get("sid").map(BrowserCookie::value), Some("new"));
    assert!(jar.contains("other"));
    assert!(!jar.contains("missing"));
    assert_eq!(jar.to_cookie_header(), "sid=new; other=keep");
}

#[test]
fn jar_ignores_session_cookies_when_computing_earliest_expiry() {
    let soon = Utc.timestamp_opt(1_700_000_000, 0).single().expect("ts");
    let later = Utc.timestamp_opt(1_900_000_000, 0).single().expect("ts");
    let jar = CookieJar::new(vec![
        cookie("session", "v"),
        cookie("a", "v").with_expiry(Some(later)),
        cookie("b", "v").with_expiry(Some(soon)),
    ]);
    assert_eq!(jar.earliest_expiry(), Some(soon));

    let session_only = CookieJar::new(vec![cookie("session", "v")]);
    assert!(session_only.earliest_expiry().is_none());
}

#[test]
fn jar_debug_output_lists_names_without_values() {
    let jar = CookieJar::new(vec![cookie("sid", "top-secret")]);
    let rendered = format!("{jar:?}");
    assert!(rendered.contains("sid"));
    assert!(!rendered.contains("top-secret"));
    assert!(rendered.contains("count"));
}

#[test]
fn empty_jar_is_empty() {
    let jar = CookieJar::default();
    assert!(jar.is_empty());
    assert_eq!(jar.len(), 0);
    assert_eq!(jar.to_cookie_header(), "");
    assert_eq!(jar.iter().count(), 0);
}
