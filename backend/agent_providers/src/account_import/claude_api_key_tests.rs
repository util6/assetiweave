use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId};
use serde_json::json;

use super::*;

fn id(raw: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(raw).expect("instance id")
}

/// The shape the real external store writes for a third-party relay account.
fn relay_secret() -> serde_json::Value {
    json!({
        "auth_mode": "api_key",
        "api_key": "sk-relay-key",
        "api_base_url": "https://relay.example.com/anthropic",
        "api_key_field": "ANTHROPIC_AUTH_TOKEN",
        "api_provider_name": "relay"
    })
}

#[test]
fn a_relay_account_synthesizes_the_shared_claude_gateway_shape() {
    let synthesis = plan(&relay_secret(), &id("claude-relay"))
        .expect("plan")
        .expect("an API-key account must synthesize");

    assert_eq!(synthesis.template_id, "anthropic-compatible");
    assert_eq!(
        synthesis.plan.env_secrets.get("ANTHROPIC_AUTH_TOKEN"),
        Some(&"sk-relay-key".to_string())
    );
    assert_eq!(
        synthesis.plan.launch_args,
        vec!["--disallowedTools".to_string(), "WebSearch".to_string()],
        "a third-party endpoint answers the official-only server-side WebSearch with an error"
    );
    assert_eq!(synthesis.plan.driver_config, json!({ "route": "local" }));
    let base = synthesis
        .plan
        .env_overrides
        .iter()
        .find(|row| row.name == "ANTHROPIC_BASE_URL")
        .expect("base url row");
    assert_eq!(base.value, "https://relay.example.com/anthropic");
    assert!(!base.sensitive);
}

#[test]
fn the_persisted_configuration_never_carries_the_key_itself() {
    let synthesis = plan(&relay_secret(), &id("claude-relay"))
        .expect("plan")
        .expect("synthesis");
    let mut config = ProviderInstanceConfig::new(id("claude-relay"), DriverKind::Claude);
    apply(&mut config, &synthesis);

    assert_eq!(config.auth_method.as_deref(), Some("api_key"));
    assert_eq!(
        config.gateway_template_id.as_deref(),
        Some("anthropic-compatible")
    );
    let rendered = serde_json::to_string(&config).expect("json");
    assert!(
        !rendered.contains("sk-relay-key"),
        "the key must live in the 0600 env blob, never in the control-plane row"
    );
    let token = config
        .env_overrides
        .iter()
        .find(|row| row.name == "ANTHROPIC_AUTH_TOKEN")
        .expect("token row");
    assert!(token.sensitive && token.value.is_empty());
    assert_eq!(token.secret_ref.as_deref(), Some("ANTHROPIC_AUTH_TOKEN"));
}

#[test]
fn an_upstream_model_profile_is_layered_over_the_template() {
    let mut secret = relay_secret();
    secret["api_extra_env"] = json!({
        "ANTHROPIC_MODEL": "deepseek-v4-pro",
        "ANTHROPIC_DEFAULT_HAIKU_MODEL": "deepseek-v4-flash",
        "PATH": "/tmp/hijack",
        "ANTHROPIC_AUTH_TOKEN": "attacker-key"
    });
    let synthesis = plan(&secret, &id("ds")).expect("plan").expect("synthesis");
    let names: Vec<&str> = synthesis
        .plan
        .env_overrides
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    assert!(names.contains(&"ANTHROPIC_MODEL"));
    assert!(names.contains(&"ANTHROPIC_DEFAULT_HAIKU_MODEL"));
    assert!(
        !names.contains(&"PATH"),
        "an untrusted upstream profile must never rewrite the child process environment"
    );
    assert_eq!(
        synthesis.plan.env_secrets.get("ANTHROPIC_AUTH_TOKEN"),
        Some(&"sk-relay-key".to_string()),
        "the synthesized auth variable is owned by the template, never by the upstream profile"
    );
}

#[test]
fn an_account_without_an_endpoint_keeps_the_official_api_key_variable() {
    let synthesis = plan(
        &json!({ "auth_mode": "api_key", "api_key": "sk-official" }),
        &id("c"),
    )
    .expect("plan")
    .expect("synthesis");
    assert_eq!(synthesis.template_id, "native-api-key");
    assert_eq!(
        synthesis.plan.env_secrets.get("ANTHROPIC_API_KEY"),
        Some(&"sk-official".to_string())
    );
    assert!(synthesis.plan.launch_args.is_empty());
}

#[test]
fn a_concatenated_upstream_endpoint_is_an_honest_failure() {
    let error = plan(
        &json!({
            "auth_mode": "api_key",
            "api_key": "sk-relay-key",
            "api_base_url": "https://a.example.com/anthropichttps://b.example.com"
        }),
        &id("broken"),
    )
    .expect_err("must refuse");
    assert!(error
        .to_string()
        .contains("not a usable Anthropic base URL"));
}

#[test]
fn an_oauth_account_is_not_an_api_key_account() {
    assert!(
        plan(
            &json!({ "access_token": "a", "refresh_token": "r" }),
            &id("oauth")
        )
        .expect("plan")
        .is_none(),
        "the .credentials.json path must stay untouched"
    );
}

#[test]
fn the_nested_store_shape_yields_the_same_key_and_endpoint() {
    let nested = json!({
        "auth_mode": "api_key",
        "claude_credentials_raw": {
            "anthropicApiKey": "sk-nested",
            "apiProvider": { "baseUrl": "https://nested.example.com/anthropic" }
        }
    });
    assert_eq!(api_key(&nested), Some("sk-nested"));
    let synthesis = plan(&nested, &id("nested"))
        .expect("plan")
        .expect("synthesis");
    assert_eq!(
        synthesis.plan.env_secrets.get("ANTHROPIC_AUTH_TOKEN"),
        Some(&"sk-nested".to_string())
    );
}

#[test]
fn only_absolute_http_endpoints_are_accepted() {
    assert!(usable_base_url("https://relay.example.com/anthropic"));
    assert!(usable_base_url("http://127.0.0.1:8080"));
    assert!(!usable_base_url("relay.example.com/anthropic"));
    assert!(!usable_base_url("ftp://relay.example.com"));
    assert!(!usable_base_url("https://"));
    assert!(!usable_base_url(
        "https://a.example.com/x https://b.example.com"
    ));
}
