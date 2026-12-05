use super::*;
use chrono::TimeZone;

#[test]
fn usage_limit_error_preserves_resets_at_across_json_roundtrip() {
    let reset = Utc
        .with_ymd_and_hms(2026, 12, 1, 8, 30, 0)
        .single()
        .expect("valid utc timestamp");
    let err = ProviderError::usage_limit(Some(reset), "Weekly limit exhausted");

    assert!(err.is_usage_limit());
    assert_eq!(err.resets_at(), Some(reset));
    assert!(err.is_retryable());
    assert_eq!(err.error_code(), "usage_limit");

    let json = serde_json::to_string(&err).expect("serialize usage limit error");
    assert!(json.contains("\"kind\":\"usage_limit\""));
    assert!(json.contains("2026-12-01T08:30:00Z"));

    let decoded: ProviderError =
        serde_json::from_str(&json).expect("deserialize usage limit error");
    assert_eq!(decoded, err);
}

#[test]
fn error_retryability_and_codes_match_contract_classification() {
    let unsupported = ProviderError::UnsupportedCapability {
        capability: "rollback".to_string(),
        message: "Provider cannot rewind native conversation".to_string(),
    };
    assert!(!unsupported.is_retryable());
    assert_eq!(unsupported.error_code(), "unsupported_capability");

    let cancelled = ProviderError::Cancelled {
        message: "Stopped by user".to_string(),
    };
    assert!(!cancelled.is_retryable());
    assert_eq!(cancelled.error_code(), "cancelled");

    let timeout = ProviderError::Timeout {
        message: "Timed out after 30s".to_string(),
    };
    assert!(timeout.is_retryable());
    assert_eq!(timeout.error_code(), "timeout");
}
