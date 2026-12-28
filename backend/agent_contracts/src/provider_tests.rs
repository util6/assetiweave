use super::*;

#[test]
fn permission_mode_respects_ceiling_and_unoffered_fallback() {
    assert_eq!(PermissionMode::default(), PermissionMode::Supervised);
    assert!(PermissionMode::FullAccess.exceeds_ceiling(Some(PermissionMode::AutoAcceptEdits)));
    assert!(!PermissionMode::AutoAcceptEdits.exceeds_ceiling(Some(PermissionMode::Auto)));
    assert_eq!(
        PermissionMode::FullAccess.clamp_to_ceiling(Some(PermissionMode::AutoAcceptEdits)),
        PermissionMode::AutoAcceptEdits
    );

    let supported = [PermissionMode::Supervised, PermissionMode::AutoAcceptEdits];
    assert_eq!(
        PermissionMode::FullAccess.fallback_if_unoffered(&supported),
        PermissionMode::Supervised
    );
    assert_eq!(
        PermissionMode::AutoAcceptEdits.fallback_if_unoffered(&supported),
        PermissionMode::AutoAcceptEdits
    );
}

#[test]
fn default_model_sentinel_detection_is_case_insensitive() {
    assert!(is_default_model_sentinel("Default"));
    assert!(is_default_model_sentinel(" default "));
    assert!(!is_default_model_sentinel("gpt-5.4"));
}

#[test]
fn provider_instance_config_defaults_to_t3_isolated_and_redacts_secrets_in_debug() {
    let instance_id = ProviderInstanceId::parse("claude-work").expect("valid id");
    let mut config = ProviderInstanceConfig::new(instance_id, DriverKind::Claude);
    assert_eq!(config.storage_layout, StorageLayout::AuthOverlay);
    assert!(config.enabled);

    config.env_overrides.push(ProviderEnvVar {
        name: "ANTHROPIC_API_KEY".to_string(),
        value: "sk-ant-secret-123".to_string(),
        sensitive: true,
        secret_ref: None,
    });
    assert!(config.validate().is_ok());

    let debug = format!("{config:?}");
    assert!(!debug.contains("sk-ant-secret-123"));
    assert!(debug.contains("<redacted>"));
}

#[test]
fn usage_limit_window_validates_bounds_and_computes_remaining() {
    let valid = UsageLimitWindow {
        id: "weekly".to_string(),
        kind: UsageWindowKind::Weekly,
        label: "Weekly Quota".to_string(),
        model_ids: Vec::new(),
        used_percent: 35.5,
        resets_at: None,
        window_duration_mins: Some(10_080),
    };
    assert!(valid.validate().is_ok());
    assert!((valid.remaining_percent() - 64.5).abs() < f64::EPSILON);

    let invalid = UsageLimitWindow {
        used_percent: 105.0,
        ..valid
    };
    assert!(invalid.validate().is_err());
}

#[test]
fn provider_status_snapshot_roundtrips_json_and_generates_schema() {
    let snapshot = ProviderStatusSnapshot {
        instance_id: ProviderInstanceId::parse("codex-main").expect("valid id"),
        driver: DriverKind::Codex,
        display_name: Some("Codex Main".to_string()),
        enabled: true,
        installed: true,
        available: true,
        state: ProviderHealthState::Ready,
        auth_status: ProviderAuthStatus::Authenticated,
        account_identifier: Some("dev@example.com".to_string()),
        version: Some("0.50.0".to_string()),
        probed_version: Some("0.50.0".to_string()),
        probed_config_fingerprint: None,
        capabilities: ProviderCapabilities {
            probe_state: CapabilityProbeState::Confirmed,
            supports_streaming: true,
            supports_conversation_rollback: true,
            supported_permission_modes: vec![
                PermissionMode::Supervised,
                PermissionMode::FullAccess,
            ],
            ..Default::default()
        },
        models: vec![ModelDescriptor::simple("gpt-6-astra", "GPT-6 Astra")],
        models_retained: false,
        usage_limits: None,
        checked_at: Utc::now(),
        error_code: None,
        message: None,
        retryable: None,
        cooldown_until: None,
        model_verifications: std::collections::BTreeMap::new(),
        last_probe_session: None,
    };

    let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let decoded: ProviderStatusSnapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");
    assert_eq!(decoded, snapshot);

    let schema = schemars::schema_for!(ProviderStatusSnapshot);
    let schema_json = serde_json::to_value(&schema).expect("schema to json");
    assert!(schema_json.get("properties").is_some() || schema_json.get("$defs").is_some());
}

#[test]
fn capability_truth_defaults_to_unprobed_and_absorbs_legacy_rows() {
    // A row persisted before capability confirmation existed must still deserialize, and it
    // must read as「待探活确认」rather than as a fake supported badge.
    let legacy = serde_json::json!({
        "instance_id": "codex-main",
        "driver": "codex",
        "enabled": true,
        "installed": true,
        "available": true,
        "state": "ready",
        "auth_status": "authenticated",
        "version": "0.50.0",
        "checked_at": "2026-12-09T00:00:00Z"
    });
    let decoded: ProviderStatusSnapshot =
        serde_json::from_value(legacy).expect("legacy snapshot must deserialize");

    assert_eq!(
        decoded.capabilities.probe_state,
        CapabilityProbeState::Unprobed
    );
    assert_eq!(decoded.probed_version, None);
    assert!(!decoded.capabilities.supports_ephemeral_session);
    assert!(!decoded.capabilities.supports_image_input);
    assert!(!decoded.capabilities.supports_audio_input);
    assert!(!decoded.capabilities.supports_embedded_context);
    assert!(!decoded.capabilities.supports_native_system_instruction);
    assert!(!decoded.capabilities.supports_native_structured_output);

    let legacy_model = serde_json::json!({
        "slug": "gpt-4o-mini",
        "name": "GPT-4o Mini"
    });
    let model: ModelDescriptor =
        serde_json::from_value(legacy_model).expect("legacy model must deserialize");
    assert_eq!(model.structured_json_schema, None);
    assert_eq!(model.temperature, None);
}

#[test]
fn capability_probe_state_wire_names_are_stable() {
    assert_eq!(
        serde_json::to_value(CapabilityProbeState::Unprobed).expect("unprobed"),
        serde_json::json!("unprobed")
    );
    assert_eq!(
        serde_json::to_value(CapabilityProbeState::Confirmed).expect("confirmed"),
        serde_json::json!("confirmed")
    );
    assert_eq!(
        serde_json::to_value(CapabilityProbeState::VersionChangedNeedsRevalidation)
            .expect("revalidate"),
        serde_json::json!("version_changed_needs_revalidation")
    );
    assert_eq!(
        CapabilityProbeState::default(),
        CapabilityProbeState::Unprobed
    );
}
