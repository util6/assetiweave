use std::collections::BTreeMap;

use chrono::{Duration, TimeZone, Utc};

use crate::{
    ids::{DriverKind, ProviderInstanceId},
    provider::{
        CapabilityProbeState, ProviderAuthStatus, ProviderCapabilities, ProviderHealthState,
        ProviderStatusSnapshot,
    },
};

use super::{ConnectivityStatus, ModelVerificationRecord, ProbeSessionReceipt};

fn base_snapshot() -> ProviderStatusSnapshot {
    ProviderStatusSnapshot {
        instance_id: ProviderInstanceId::parse("codex-work").expect("instance"),
        driver: DriverKind::Codex,
        display_name: Some("Codex Work".to_string()),
        enabled: true,
        installed: true,
        available: true,
        state: ProviderHealthState::Ready,
        auth_status: ProviderAuthStatus::Authenticated,
        account_identifier: None,
        version: Some("1.0.0".to_string()),
        probed_version: Some("1.0.0".to_string()),
        probed_config_fingerprint: Some("v1:abc".to_string()),
        capabilities: ProviderCapabilities {
            probe_state: CapabilityProbeState::Confirmed,
            ..ProviderCapabilities::default()
        },
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: Utc.with_ymd_and_hms(2026, 12, 22, 1, 0, 0).unwrap(),
        error_code: None,
        message: None,
        retryable: None,
        cooldown_until: None,
        model_verifications: BTreeMap::new(),
        last_probe_session: None,
    }
}

#[test]
fn connectivity_status_enforces_single_precedence_order() {
    let now = Utc.with_ymd_and_hms(2026, 12, 22, 2, 0, 0).unwrap();

    let connected = base_snapshot();
    assert_eq!(
        connected.connectivity_status_at(now),
        ConnectivityStatus::Connected
    );
    assert!(connected.connectivity_status_at(now).is_dispatch_ready());

    // Disabled always wins over auth/error.
    let mut disabled = base_snapshot();
    disabled.enabled = false;
    disabled.auth_status = ProviderAuthStatus::Unauthenticated;
    disabled.state = ProviderHealthState::Error;
    assert_eq!(
        disabled.connectivity_status_at(now),
        ConnectivityStatus::Disabled
    );

    // Explicit Disabled state also wins.
    let mut disabled_state = base_snapshot();
    disabled_state.state = ProviderHealthState::Disabled;
    assert_eq!(
        disabled_state.connectivity_status_at(now),
        ConnectivityStatus::Disabled
    );

    // Auth failure wins over error and confirmed capabilities.
    let mut unauth = base_snapshot();
    unauth.auth_status = ProviderAuthStatus::Unauthenticated;
    assert_eq!(
        unauth.connectivity_status_at(now),
        ConnectivityStatus::AuthRequired
    );
    assert!(!unauth.connectivity_status_at(now).is_dispatch_ready());

    let mut auth_code = base_snapshot();
    auth_code.error_code = Some("auth_required".to_string());
    assert_eq!(
        auth_code.connectivity_status_at(now),
        ConnectivityStatus::AuthRequired
    );

    // Active cooldown forces Error even if state was Ready.
    let mut cooldown = base_snapshot();
    cooldown.cooldown_until = Some(now + Duration::minutes(5));
    assert_eq!(
        cooldown.connectivity_status_at(now),
        ConnectivityStatus::Error
    );

    // Expired cooldown does not block a healthy snapshot.
    let mut expired = base_snapshot();
    expired.cooldown_until = Some(now - Duration::seconds(1));
    assert_eq!(
        expired.connectivity_status_at(now),
        ConnectivityStatus::Connected
    );

    // Unavailable / Error / non-auth error_code map to Error.
    let mut unavailable = base_snapshot();
    unavailable.available = false;
    assert_eq!(
        unavailable.connectivity_status_at(now),
        ConnectivityStatus::Error
    );

    let mut err_code = base_snapshot();
    err_code.error_code = Some("timeout".to_string());
    assert_eq!(
        err_code.connectivity_status_at(now),
        ConnectivityStatus::Error
    );

    // Warning / Unprobed / NeedsRevalidation map to Unverified.
    let mut warning = base_snapshot();
    warning.state = ProviderHealthState::Warning;
    assert_eq!(
        warning.connectivity_status_at(now),
        ConnectivityStatus::Unverified
    );

    let mut unprobed = base_snapshot();
    unprobed.capabilities.probe_state = CapabilityProbeState::Unprobed;
    assert_eq!(
        unprobed.connectivity_status_at(now),
        ConnectivityStatus::Unverified
    );

    let mut version_changed = base_snapshot();
    version_changed.capabilities.probe_state =
        CapabilityProbeState::VersionChangedNeedsRevalidation;
    assert_eq!(
        version_changed.connectivity_status_at(now),
        ConnectivityStatus::Unverified
    );

    let mut config_changed = base_snapshot();
    config_changed.capabilities.probe_state = CapabilityProbeState::ConfigChangedNeedsRevalidation;
    assert_eq!(
        config_changed.connectivity_status_at(now),
        ConnectivityStatus::Unverified
    );
    assert!(CapabilityProbeState::ConfigChangedNeedsRevalidation.needs_revalidation());
    assert!(!CapabilityProbeState::ConfigChangedNeedsRevalidation.is_confirmed());
}

#[test]
fn legacy_snapshot_json_deserializes_with_defaults() {
    let raw = serde_json::json!({
        "instance_id": "codex-work",
        "driver": "codex",
        "enabled": true,
        "installed": true,
        "available": true,
        "state": "ready",
        "auth_status": "authenticated",
        "capabilities": { "probe_state": "confirmed" },
        "models": [],
        "checked_at": "2026-12-22T01:00:00Z"
    });
    let snapshot: ProviderStatusSnapshot = serde_json::from_value(raw).expect("deserialize");
    assert!(snapshot.probed_config_fingerprint.is_none());
    assert!(snapshot.retryable.is_none());
    assert!(snapshot.cooldown_until.is_none());
    assert!(snapshot.model_verifications.is_empty());
    assert!(snapshot.last_probe_session.is_none());
}

#[test]
fn new_connectivity_types_roundtrip_snake_case() {
    let now = Utc.with_ymd_and_hms(2026, 12, 22, 3, 0, 0).unwrap();
    let record = ModelVerificationRecord {
        verified: true,
        checked_at: now,
        elapsed_ms: 420,
        error_code: None,
        diagnostic: None,
        session_deleted: Some(true),
    };
    let receipt = ProbeSessionReceipt {
        driver: DriverKind::Antigravity,
        instance_id: ProviderInstanceId::parse("agy-work").expect("instance"),
        native_session_id: "sess-123".to_string(),
        origin: "active_probe".to_string(),
        execution_purpose: None,
        session_deleted: false,
        created_at: now,
    };
    let mut snapshot = base_snapshot();
    snapshot
        .model_verifications
        .insert("gpt-6".to_string(), record);
    snapshot.last_probe_session = Some(receipt);
    snapshot.retryable = Some(true);
    snapshot.cooldown_until = Some(now + Duration::minutes(1));

    let json = serde_json::to_value(&snapshot).expect("serialize");
    assert_eq!(json["retryable"], true);
    assert_eq!(json["last_probe_session"]["native_session_id"], "sess-123");
    assert_eq!(json["model_verifications"]["gpt-6"]["elapsed_ms"], 420);
    let back: ProviderStatusSnapshot = serde_json::from_value(json).expect("roundtrip");
    assert_eq!(back, snapshot);
    assert_eq!(
        serde_json::to_value(CapabilityProbeState::ConfigChangedNeedsRevalidation).unwrap(),
        serde_json::json!("config_changed_needs_revalidation")
    );
    assert_eq!(ConnectivityStatus::AuthRequired.as_str(), "auth_required");
}
