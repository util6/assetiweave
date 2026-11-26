use agent_contracts::ProviderError;

use super::{classify_failure, classify_process_exit};

#[test]
fn classifies_usage_limit_with_reset_timestamp() {
    let error = classify_failure(
        "429 rate limit exceeded; resets at 2026-11-27T10:30:00Z please retry later",
    );
    match error {
        ProviderError::UsageLimit {
            resets_at,
            code,
            message,
            ..
        } => {
            assert_eq!(
                resets_at.expect("reset").to_rfc3339(),
                "2026-11-27T10:30:00+00:00"
            );
            assert_eq!(code.as_deref(), Some("usage_limit"));
            assert!(message.contains("rate limit"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn classifies_quota_exhaustion() {
    assert!(classify_failure("You have exceeded your current quota").is_usage_limit());
}

#[test]
fn classifies_authentication_failure() {
    let error = classify_failure("401 Unauthorized: invalid api key");
    assert!(matches!(
        error,
        ProviderError::AuthRequired {
            requires_sign_in: true,
            ..
        }
    ));
}

#[test]
fn classifies_missing_executable() {
    let error = classify_failure("spawn failed: No such file or directory (os error 2)");
    assert!(matches!(error, ProviderError::RuntimeUnavailable { .. }));
}

#[test]
fn classifies_timeout() {
    let error = classify_failure("request timed out after 30s");
    assert!(matches!(error, ProviderError::Timeout { .. }));
}

#[test]
fn falls_back_to_retryable_protocol_error() {
    let error = classify_failure("agent sent a malformed notification");
    assert!(matches!(
        error,
        ProviderError::Protocol {
            retryable: true,
            ..
        }
    ));
}

#[test]
fn process_exit_preserves_auth_classification() {
    let error = classify_process_exit(Some(1), None, "please log in to continue");
    assert!(matches!(error, ProviderError::AuthRequired { .. }));
}

#[test]
fn plain_process_exit_becomes_process_exited() {
    let error = classify_process_exit(Some(137), Some("SIGKILL"), "killed");
    match error {
        ProviderError::ProcessExited {
            code,
            signal,
            retryable,
            ..
        } => {
            assert_eq!(code, Some(137));
            assert_eq!(signal.as_deref(), Some("SIGKILL"));
            assert!(retryable);
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn empty_message_is_not_retryable() {
    let error = classify_failure("   ");
    assert!(!error.is_retryable());
}
