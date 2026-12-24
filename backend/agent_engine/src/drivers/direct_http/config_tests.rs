use agent_contracts::{DriverKind, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId};
use serde_json::json;

use super::*;

fn instance(
    driver_config: Option<serde_json::Value>,
    env: Vec<ProviderEnvVar>,
) -> ProviderInstanceConfig {
    let mut cfg = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("openai-test").expect("valid id"),
        DriverKind::DirectHttp,
    );
    cfg.driver_config = driver_config;
    cfg.env_overrides = env;
    cfg
}

#[test]
fn defaults_to_openai_chat_and_allows_empty_api_key() {
    let cfg = DirectHttpConfig::from_instance_config(&instance(None, Vec::new())).expect("parse");
    assert_eq!(cfg.base_url, DEFAULT_OPENAI_BASE_URL);
    assert_eq!(cfg.wire_api, InferenceWireApi::OpenAiChatCompletions);
    assert_eq!(cfg.api_key, None);
    assert_eq!(cfg.endpoint("/models"), "https://api.openai.com/v1/models");
}

#[test]
fn parses_responses_dialect_strips_trailing_slash_and_redacts_secret_in_debug() {
    let cfg = DirectHttpConfig::from_instance_config(&instance(
        Some(json!({
            "baseUrl": "http://127.0.0.1:11434/v1///",
            "wireApi": "openai_responses",
            "timeoutMs": 15000
        })),
        vec![ProviderEnvVar {
            name: OPENAI_API_KEY_ENV.to_string(),
            value: "sk-super-secret".to_string(),
            sensitive: true,
            secret_ref: Some(OPENAI_API_KEY_ENV.to_string()),
        }],
    ))
    .expect("parse");
    assert_eq!(cfg.base_url, "http://127.0.0.1:11434/v1");
    assert_eq!(cfg.wire_api, InferenceWireApi::OpenAiResponses);
    assert_eq!(cfg.api_key.as_deref(), Some("sk-super-secret"));
    assert_eq!(cfg.timeout_ms, Some(15_000));
    let dbg = format!("{cfg:?}");
    assert!(!dbg.contains("sk-super-secret"));
    assert!(dbg.contains("has_api_key: true"));
}

#[test]
fn rejects_non_http_scheme_and_unknown_wire_api() {
    let bad_scheme = instance(
        Some(json!({ "baseUrl": "ftp://example.com/v1" })),
        Vec::new(),
    );
    assert!(DirectHttpConfig::from_instance_config(&bad_scheme).is_err());

    let bad_wire = instance(Some(json!({ "wireApi": "anthropic_messages" })), Vec::new());
    assert!(DirectHttpConfig::from_instance_config(&bad_wire).is_err());
}
