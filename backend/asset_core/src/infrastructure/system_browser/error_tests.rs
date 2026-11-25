use super::{BrowserEngine, BrowserReadError};

fn engine() -> BrowserEngine {
    BrowserEngine::Chrome
}

fn all_errors() -> Vec<(BrowserReadError, &'static str)> {
    vec![
        (
            BrowserReadError::BrowserRootsMissing,
            "browser_roots_missing",
        ),
        (
            BrowserReadError::BrowserRootMissing { engine: engine() },
            "browser_root_missing",
        ),
        (
            BrowserReadError::LocalStateUnreadable {
                engine: engine(),
                reason: "missing".to_string(),
            },
            "local_state_unreadable",
        ),
        (
            BrowserReadError::LocalStateInvalid {
                engine: engine(),
                reason: "broken".to_string(),
            },
            "local_state_invalid",
        ),
        (
            BrowserReadError::ProfileNotFound {
                engine: engine(),
                profile_id: "Profile 1".to_string(),
            },
            "profile_not_found",
        ),
        (BrowserReadError::InvalidProfileId, "invalid_profile_id"),
        (
            BrowserReadError::CookieDatabaseMissing {
                engine: engine(),
                profile_id: "Default".to_string(),
            },
            "cookie_database_missing",
        ),
        (
            BrowserReadError::CookieDatabaseUnreadable {
                reason: "layout".to_string(),
            },
            "cookie_database_unreadable",
        ),
        (
            BrowserReadError::PermissionDenied,
            "browser_permission_denied",
        ),
        (
            BrowserReadError::CookieDatabaseLocked,
            "cookie_database_locked",
        ),
        (
            BrowserReadError::DecryptionFailed {
                engine: engine(),
                profile_id: "Default".to_string(),
            },
            "cookie_decryption_failed",
        ),
        (BrowserReadError::NoTargetDomains, "no_target_domains"),
        (
            BrowserReadError::InvalidTargetDomain,
            "invalid_target_domain",
        ),
        (
            BrowserReadError::NoMatchingCookies { domain_count: 2 },
            "no_site_cookies_found",
        ),
        (
            BrowserReadError::InvalidCookieRecord {
                reason: "empty name".to_string(),
            },
            "invalid_cookie_record",
        ),
        (
            BrowserReadError::KeyUnavailable {
                reason: "no key".to_string(),
            },
            "cookie_key_unavailable",
        ),
        (
            BrowserReadError::UnsupportedCookieEncryption {
                reason: "keyring".to_string(),
            },
            "unsupported_cookie_encryption",
        ),
    ]
}

#[test]
fn every_error_maps_to_a_stable_code() {
    for (error, expected) in all_errors() {
        assert_eq!(error.code(), expected);
    }
}

#[test]
fn only_permission_and_lock_errors_are_retryable() {
    for (error, _) in all_errors() {
        let expected = matches!(
            error,
            BrowserReadError::PermissionDenied | BrowserReadError::CookieDatabaseLocked
        );
        assert_eq!(error.retryable(), expected, "error: {error:?}");
    }
}

#[test]
fn user_facing_hints_exist_for_recoverable_errors() {
    assert!(BrowserReadError::PermissionDenied.recovery_hint().is_some());
    assert!(BrowserReadError::CookieDatabaseLocked
        .recovery_hint()
        .is_some());
    assert!(BrowserReadError::NoMatchingCookies { domain_count: 1 }
        .recovery_hint()
        .is_some());
    assert!(BrowserReadError::BrowserRootsMissing
        .recovery_hint()
        .is_some());
    assert!(BrowserReadError::NoBrowserProfilesFound
        .recovery_hint()
        .is_some());
    assert!(BrowserReadError::InvalidProfileId.recovery_hint().is_none());
}

#[test]
fn error_messages_stay_structural_and_never_carry_cookie_values() {
    let error = BrowserReadError::InvalidCookieRecord {
        reason: "cookie name is empty".to_string(),
    };
    let rendered = format!("{error}");
    assert!(rendered.contains("cookie name is empty"));
    assert!(!rendered.contains('='));

    // 域名错误同样不回显原文，避免上游误传敏感串时被写进日志。
    let rendered = format!("{}", BrowserReadError::InvalidTargetDomain);
    assert_eq!(rendered, "target domain is invalid");
}
