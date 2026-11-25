use super::{is_same_site, normalize_target_domain, DomainMatcher};
use crate::backend::infrastructure::system_browser::error::BrowserReadError;

fn matcher(domains: &[&str]) -> DomainMatcher {
    let owned: Vec<String> = domains.iter().map(|domain| domain.to_string()).collect();
    DomainMatcher::new(&owned).expect("matcher")
}

#[test]
fn domain_cookies_match_the_site_and_its_parent_domain() {
    let matcher = matcher(&["gemini.google.com"]);

    assert!(matcher.matches_cookie(".gemini.google.com", false));
    assert!(matcher.matches_cookie("gemini.google.com", false));
    assert!(matcher.matches_cookie(".google.com", false));
    assert!(matcher.matches_cookie("GOOGLE.COM", false));
}

#[test]
fn host_only_parent_domain_cookies_are_rejected() {
    let matcher = matcher(&["gemini.google.com"]);

    // 浏览器不会把 host-only 的 `google.com` Cookie 发给子域，读它就是越界。
    assert!(!matcher.matches_cookie("google.com", true));
    assert!(matcher.matches_cookie("gemini.google.com", true));
}

#[test]
fn unrelated_sites_and_sibling_subdomains_are_rejected() {
    let matcher = matcher(&["gemini.google.com"]);

    assert!(!matcher.matches_cookie("mail.google.com", false));
    assert!(!matcher.matches_cookie("mail.google.com", true));
    assert!(!matcher.matches_cookie("evil.com", false));
    assert!(!matcher.matches_cookie("notgoogle.com", false));
    assert!(!matcher.matches_cookie("google.com.evil.com", false));
    assert!(!matcher.matches_cookie("", false));
}

#[test]
fn public_suffix_parents_are_never_accepted() {
    let deep = matcher(&["a.b.example.co.uk"]);
    assert!(deep.matches_cookie(".example.co.uk", false));
    assert!(!deep.matches_cookie(".co.uk", false));
    assert!(!deep.matches_cookie(".uk", false));

    let pages = matcher(&["site.pages.dev"]);
    assert!(pages.matches_cookie(".site.pages.dev", false));
    assert!(!pages.matches_cookie(".pages.dev", false));

    let github = matcher(&["someone.github.io"]);
    assert!(!github.matches_cookie(".github.io", false));
}

#[test]
fn public_suffix_targets_are_rejected() {
    for domain in ["co.uk", "github.io", "pages.dev"] {
        let error = normalize_target_domain(domain).expect_err("error");
        assert_eq!(error.code(), "invalid_target_domain");
    }
}

#[test]
fn multiple_targets_are_deduplicated_and_ordered() {
    let matcher = matcher(&["chatgpt.com", "ChatGPT.com", ".openai.com"]);
    assert_eq!(matcher.targets(), ["chatgpt.com", "openai.com"]);
    assert!(matcher.matches_cookie(".openai.com", false));
    // 子域 Cookie 不会被发往父域，因此不读取（严格白名单）。
    assert!(!matcher.matches_cookie("auth.openai.com", true));
}

#[test]
fn target_domains_are_normalized_from_urls_and_ports() {
    assert_eq!(
        normalize_target_domain("https://chatgpt.com/backend-api/conversation?x=1").expect("host"),
        "chatgpt.com"
    );
    assert_eq!(
        normalize_target_domain("  .Example.COM:8443 ").expect("host"),
        "example.com"
    );
    assert_eq!(
        normalize_target_domain("user:pw@chat.openai.com/path").expect("host"),
        "chat.openai.com"
    );
    assert_eq!(
        normalize_target_domain("localhost").expect("host"),
        "localhost"
    );
}

#[test]
fn invalid_target_domains_are_rejected_without_echoing_input() {
    for domain in [
        "",
        "   ",
        "com",
        "*.example.com",
        "exa mple.com",
        "a..b",
        "https://",
    ] {
        let error = normalize_target_domain(domain).expect_err("error");
        assert_eq!(error.code(), "invalid_target_domain", "domain: {domain}");
        assert_eq!(error.to_string(), "target domain is invalid");
    }
}

#[test]
fn empty_target_list_is_a_structured_error() {
    let error = DomainMatcher::new(&[]).expect_err("error");
    assert_eq!(error, BrowserReadError::NoTargetDomains);
    assert_eq!(error.code(), "no_target_domains");
}

#[test]
fn sql_patterns_cover_host_and_dotted_variants() {
    let matcher = matcher(&["gemini.google.com"]);
    let patterns = matcher.sql_host_patterns();

    assert!(patterns.contains(&"gemini.google.com".to_string()));
    assert!(patterns.contains(&".gemini.google.com".to_string()));
    assert!(patterns.contains(&"google.com".to_string()));
    assert!(patterns.contains(&".google.com".to_string()));
    assert!(!patterns.contains(&"com".to_string()));
    assert!(!patterns.contains(&".com".to_string()));
}

#[test]
fn deep_subdomains_stop_before_the_public_suffix() {
    let matcher = matcher(&["a.b.example.co.uk"]);
    let patterns = matcher.sql_host_patterns();

    assert!(patterns.contains(&"b.example.co.uk".to_string()));
    assert!(patterns.contains(&"example.co.uk".to_string()));
    assert!(!patterns.contains(&"co.uk".to_string()));
    assert!(!patterns.contains(&".co.uk".to_string()));
}

#[test]
fn same_site_check_accepts_family_members_and_rejects_strangers() {
    assert!(is_same_site("chatgpt.com", "chatgpt.com"));
    assert!(is_same_site(".chatgpt.com", "chatgpt.com"));
    assert!(is_same_site("chat.openai.com", "openai.com"));
    assert!(is_same_site("openai.com", "chat.openai.com"));

    assert!(!is_same_site("evil.com", "chatgpt.com"));
    assert!(!is_same_site("notchatgpt.com", "chatgpt.com"));
    assert!(!is_same_site("co.uk", "example.co.uk"));
    assert!(!is_same_site("com", "chatgpt.com"));
    assert!(!is_same_site("", "chatgpt.com"));
}
