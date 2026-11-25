use super::ManualCredentialError;

#[test]
fn every_error_maps_to_a_stable_code() {
    let errors: Vec<(ManualCredentialError, &str)> = vec![
        (ManualCredentialError::EmptyInput, "manual_input_empty"),
        (
            ManualCredentialError::InputTooLarge { limit: 10 },
            "manual_input_too_large",
        ),
        (
            ManualCredentialError::FormatUnrecognized,
            "manual_format_unrecognized",
        ),
        (
            ManualCredentialError::CurlInvalid {
                reason: "x".to_string(),
            },
            "manual_curl_invalid",
        ),
        (
            ManualCredentialError::CurlOptionUnsupported {
                option: "-b @file".to_string(),
            },
            "manual_curl_option_unsupported",
        ),
        (
            ManualCredentialError::CookieHeaderInvalid {
                reason: "x".to_string(),
            },
            "manual_cookie_header_invalid",
        ),
        (
            ManualCredentialError::JsonInvalid {
                reason: "x".to_string(),
            },
            "manual_json_invalid",
        ),
        (
            ManualCredentialError::CookieInvalid {
                reason: "x".to_string(),
            },
            "manual_cookie_invalid",
        ),
        (
            ManualCredentialError::DomainMissing,
            "manual_domain_missing",
        ),
        (
            ManualCredentialError::NoCookiesFound,
            "manual_no_cookies_found",
        ),
    ];

    for (error, code) in errors {
        assert_eq!(error.code(), code);
    }
}

#[test]
fn hints_exist_for_user_recoverable_failures() {
    assert!(ManualCredentialError::EmptyInput.recovery_hint().is_some());
    assert!(ManualCredentialError::FormatUnrecognized
        .recovery_hint()
        .is_some());
    assert!(ManualCredentialError::NoCookiesFound
        .recovery_hint()
        .is_some());
    assert!(ManualCredentialError::CurlOptionUnsupported {
        option: "-b @file".to_string()
    }
    .recovery_hint()
    .is_some());
    assert!(ManualCredentialError::JsonInvalid {
        reason: "line 1".to_string()
    }
    .recovery_hint()
    .is_none());
}
