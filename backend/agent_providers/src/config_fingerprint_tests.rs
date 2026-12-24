use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    StorageLayout,
};
use serde_json::json;

use super::compute_config_fingerprint;

fn base_config() -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude-work").expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = StorageLayout::AuthOverlay;
    config.auth_method = Some("api_key".to_string());
    config.isolated_dir = Some(PortablePath::parse("@local-data/claude-work").expect("path"));
    config.env_overrides = vec![
        ProviderEnvVar {
            name: "ANTHROPIC_BASE_URL".to_string(),
            value: "https://example.test".to_string(),
            sensitive: false,
            secret_ref: None,
        },
        ProviderEnvVar {
            name: "ANTHROPIC_API_KEY".to_string(),
            value: String::new(),
            sensitive: true,
            secret_ref: Some("ANTHROPIC_API_KEY".to_string()),
        },
    ];
    config.driver_config = Some(json!({ "b": 2, "a": { "y": 1, "x": 2 } }));
    config
}

#[test]
fn ignores_display_and_routing_metadata_changes() {
    let base = base_config();
    let baseline = compute_config_fingerprint(&base, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None);
    assert!(baseline.starts_with("v1:"));

    let mut renamed = base.clone();
    renamed.display_name = Some("Renamed Account".to_string());
    renamed.accent_color = Some("#ff0000".to_string());
    renamed.role_notes = Some("primary coding".to_string());
    renamed.plan_label = Some("Pro".to_string());
    renamed.plan_label_source = Some("manual".to_string());
    renamed.default_model = Some("claude-sonnet".to_string());
    renamed.enabled = false;
    renamed.account_identifier = Some("alice@example.com".to_string());
    renamed.import_source = Some("manual:abc".to_string());

    assert_eq!(
        compute_config_fingerprint(&renamed, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None),
        baseline
    );
}

#[test]
fn canonicalizes_env_order_and_driver_config_keys() {
    let base = base_config();
    let baseline = compute_config_fingerprint(&base, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None);

    let mut reordered = base.clone();
    reordered.env_overrides.reverse();
    reordered.driver_config = Some(json!({ "a": { "x": 2, "y": 1 }, "b": 2 }));

    assert_eq!(
        compute_config_fingerprint(&reordered, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None),
        baseline
    );
}

#[test]
fn changes_whenever_connection_fields_or_secrets_change() {
    let base = base_config();
    let baseline = compute_config_fingerprint(&base, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None);

    let mut url_changed = base.clone();
    url_changed.env_overrides[0].value = "https://other.test".to_string();
    assert_ne!(
        compute_config_fingerprint(&url_changed, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None),
        baseline
    );

    assert_ne!(
        compute_config_fingerprint(&base, Some(br#"{"ANTHROPIC_API_KEY":"k2"}"#), None),
        baseline
    );
    assert_ne!(
        compute_config_fingerprint(
            &base,
            Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#),
            Some(br#"{"token":"t1"}"#)
        ),
        baseline
    );

    let mut args_changed = base.clone();
    args_changed.launch_args.push("--verbose".to_string());
    assert_ne!(
        compute_config_fingerprint(&args_changed, Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#), None),
        baseline
    );

    let mut region_changed = base.clone();
    region_changed.region = Some("china".to_string());
    assert_ne!(
        compute_config_fingerprint(
            &region_changed,
            Some(br#"{"ANTHROPIC_API_KEY":"k1"}"#),
            None
        ),
        baseline
    );
}

#[test]
fn direct_http_fingerprint_tracks_base_url_wire_api_and_api_key() {
    let mut base = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("openai-direct").expect("instance"),
        DriverKind::DirectHttp,
    );
    base.driver_config = Some(json!({
        "baseUrl": "https://api.openai.com/v1",
        "wireApi": "openai_chat"
    }));
    let baseline = compute_config_fingerprint(&base, Some(br#"{"OPENAI_API_KEY":"k1"}"#), None);

    let mut url_changed = base.clone();
    url_changed.driver_config = Some(json!({
        "baseUrl": "http://127.0.0.1:11434/v1",
        "wireApi": "openai_chat"
    }));
    assert_ne!(
        compute_config_fingerprint(&url_changed, Some(br#"{"OPENAI_API_KEY":"k1"}"#), None),
        baseline
    );

    let mut wire_changed = base.clone();
    wire_changed.driver_config = Some(json!({
        "baseUrl": "https://api.openai.com/v1",
        "wireApi": "openai_responses"
    }));
    assert_ne!(
        compute_config_fingerprint(&wire_changed, Some(br#"{"OPENAI_API_KEY":"k1"}"#), None),
        baseline
    );

    assert_ne!(
        compute_config_fingerprint(&base, Some(br#"{"OPENAI_API_KEY":"k2"}"#), None),
        baseline
    );
}
