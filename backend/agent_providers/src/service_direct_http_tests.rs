use agent_contracts::{DriverKind, InferenceWireApi, ProviderInstanceId};

use super::DirectHttpInstanceRequest;
use crate::test_support::TestService;

#[tokio::test]
async fn creates_direct_http_instance_keeping_api_key_out_of_sqlite() {
    let ts = TestService::new().await;
    let instance_id = ProviderInstanceId::parse("openai-work").expect("valid id");
    let record = ts
        .service
        .create_direct_http_instance(DirectHttpInstanceRequest {
            instance_id: instance_id.clone(),
            display_name: Some("OpenAI Work".to_string()),
            base_url: Some("https://api.openai.com/v1/".to_string()),
            wire_api: InferenceWireApi::OpenAiResponses,
            api_key: Some("sk-secret-value".to_string()),
            default_model: Some("gpt-4o-mini".to_string()),
        })
        .await
        .expect("create direct http instance");

    assert_eq!(record.config.driver, DriverKind::DirectHttp);
    assert_eq!(record.config.auth_method.as_deref(), Some("api_key"));
    assert_eq!(
        record.config.account_identifier.as_deref(),
        Some("api.openai.com")
    );
    assert_eq!(
        record.config.driver_config.as_ref().unwrap()["baseUrl"],
        "https://api.openai.com/v1"
    );
    assert_eq!(
        record.config.driver_config.as_ref().unwrap()["wireApi"],
        "openai_responses"
    );
    // Secret must never be persisted inline in SQLite config.
    let serialized = serde_json::to_string(&record.config).expect("serialize");
    assert!(!serialized.contains("sk-secret-value"));
    assert_eq!(
        ts.service.sensitive_env_names(&instance_id).expect("names"),
        std::collections::BTreeSet::from(["OPENAI_API_KEY".to_string()])
    );
}

#[tokio::test]
async fn creates_local_direct_http_instance_without_api_key() {
    let ts = TestService::new().await;
    let instance_id = ProviderInstanceId::parse("ollama-local").expect("valid id");
    let record = ts
        .service
        .create_direct_http_instance(DirectHttpInstanceRequest {
            instance_id,
            display_name: Some("Ollama".to_string()),
            base_url: Some("http://127.0.0.1:11434/v1".to_string()),
            wire_api: InferenceWireApi::OpenAiChatCompletions,
            api_key: None,
            default_model: None,
        })
        .await
        .expect("create local instance");

    assert_eq!(record.config.auth_method.as_deref(), Some("none"));
    assert_eq!(
        record.config.account_identifier.as_deref(),
        Some("127.0.0.1:11434")
    );
    assert!(record.config.env_overrides.is_empty());
}

#[tokio::test]
async fn rejects_invalid_base_url_for_direct_http() {
    let ts = TestService::new().await;
    let err = ts
        .service
        .create_direct_http_instance(DirectHttpInstanceRequest {
            instance_id: ProviderInstanceId::parse("bad-http").expect("valid id"),
            display_name: None,
            base_url: Some("ftp://invalid.local/v1".to_string()),
            wire_api: InferenceWireApi::OpenAiChatCompletions,
            api_key: None,
            default_model: None,
        })
        .await
        .expect_err("must reject ftp");
    assert!(err.to_string().contains("http://"));
}
