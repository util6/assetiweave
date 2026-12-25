use agent_contracts::{
    DriverKind, ProviderEnvVar, ProviderError, ProviderInstanceConfig, ProviderInstanceId,
};

use super::*;

fn instance_config() -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse("google-work").expect("id"),
        DriverKind::Antigravity,
    )
}

#[test]
fn auth_method_wire_strings_round_trip() {
    for method in [
        AntigravityAuthMethod::OAuthPersonal,
        AntigravityAuthMethod::OAuthBusiness,
        AntigravityAuthMethod::GeminiApiKey,
        AntigravityAuthMethod::AgentPlatform,
    ] {
        assert_eq!(AntigravityAuthMethod::parse(method.as_str()), Some(method));
    }
    assert_eq!(AntigravityAuthMethod::parse("oauth"), None);
    assert!(AntigravityAuthMethod::OAuthPersonal.uses_browser());
    assert!(!AntigravityAuthMethod::GeminiApiKey.uses_browser());
    assert_eq!(
        AntigravityAuthMethod::OAuthPersonal.label(),
        "Google account"
    );
}

#[test]
fn driver_config_payload_selects_the_account_method() {
    let mut config = instance_config();
    config.driver_config = Some(serde_json::json!({
        "auth_method": "oauth-business",
        "gcp_project": "project-a",
        "gcp_location": "global"
    }));
    let auth = AntigravityAuthConfig::from_instance_config(&config).expect("parses");
    assert_eq!(auth.auth_method, AntigravityAuthMethod::OAuthBusiness);
    assert_eq!(auth.gcp_project, "project-a");
    assert_eq!(auth.gcp_location, "global");
    assert_eq!(auth.config_issue(), None);
}

#[test]
fn top_level_auth_method_is_honored_and_invalid_methods_fail() {
    let mut config = instance_config();
    config.auth_method = Some("gemini-api-key".to_string());
    let auth = AntigravityAuthConfig::from_instance_config(&config).expect("parses");
    assert_eq!(auth.auth_method, AntigravityAuthMethod::GeminiApiKey);

    config.auth_method = Some("password".to_string());
    let error = AntigravityAuthConfig::from_instance_config(&config).expect_err("rejects");
    assert!(matches!(error, ProviderError::Validation { .. }));
}

#[test]
fn legacy_top_level_oauth_normalizes_to_oauth_personal_in_config() {
    assert_eq!(AntigravityAuthMethod::parse("oauth"), None);
    let mut config = instance_config();
    config.auth_method = Some("oauth".to_string());
    let auth = AntigravityAuthConfig::from_instance_config(&config).expect("normalizes legacy");
    assert_eq!(auth.auth_method, AntigravityAuthMethod::OAuthPersonal);
}

#[test]
fn gemini_api_key_env_override_supplies_the_credential() {
    let mut config = instance_config();
    config.auth_method = Some("gemini-api-key".to_string());
    config.env_overrides = vec![ProviderEnvVar {
        name: "GEMINI_API_KEY".to_string(),
        value: "key-from-env".to_string(),
        sensitive: true,
        secret_ref: None,
    }];
    let auth = AntigravityAuthConfig::from_instance_config(&config).expect("parses");
    assert_eq!(auth.api_key, "key-from-env");
    assert_eq!(auth.config_issue(), None);
    assert_eq!(
        auth.credential_env(),
        Some(("GEMINI_API_KEY", "key-from-env"))
    );
}

#[test]
fn missing_method_specific_fields_produce_actionable_issues() {
    let config = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::GeminiApiKey,
        ..AntigravityAuthConfig::default()
    };
    assert!(config.config_issue().expect("issue").contains("API key"));

    let business = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::OAuthBusiness,
        gcp_project: "project".to_string(),
        ..AntigravityAuthConfig::default()
    };
    assert!(business
        .config_issue()
        .expect("issue")
        .contains("project and location"));

    let platform = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::AgentPlatform,
        gcp_project: "project".to_string(),
        gcp_location: "us".to_string(),
        ..AntigravityAuthConfig::default()
    };
    assert_eq!(platform.config_issue(), None);
}

#[test]
fn profile_settings_name_the_selected_method_without_credentials() {
    let config = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::AgentPlatform,
        api_key: "secret".to_string(),
        gcp_project: "project".to_string(),
        gcp_location: "global".to_string(),
    };
    let rendered = config.profile_settings_json();
    assert!(rendered.ends_with('\n'));
    let value: serde_json::Value = serde_json::from_str(rendered.trim()).expect("json");
    assert_eq!(value["auth"]["type"], "agent-platform");
    assert_eq!(value["gcp"]["project"], "project");
    assert_eq!(value["gcp"]["location"], "global");
    assert!(!rendered.contains("secret"));
}
