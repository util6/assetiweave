use agent_contracts::{DriverKind, ProviderInstanceId};
use serde_json::json;

use super::*;
use crate::test_support::TestService;

fn request(template_id: &str, host: DriverKind, id: &str) -> GatewayInstanceRequest {
    GatewayInstanceRequest {
        template_id: template_id.to_string(),
        host,
        instance_id: ProviderInstanceId::parse(id).expect("id"),
        display_name: None,
        base_url: None,
        api_key: "sk-super-secret-gateway-key".to_string(),
        default_model: None,
    }
}

#[tokio::test]
async fn a_gateway_instance_never_stores_its_api_key_in_the_control_plane() {
    let harness = TestService::new().await;
    let record = harness
        .service
        .create_gateway_instance(request("deepseek", DriverKind::Claude, "ds-work"))
        .await
        .expect("created");

    assert_eq!(
        record.config.gateway_template_id.as_deref(),
        Some("deepseek")
    );
    assert_eq!(record.config.auth_method.as_deref(), Some("api_key"));

    let sensitive = record
        .config
        .env_overrides
        .iter()
        .find(|row| row.name == "ANTHROPIC_AUTH_TOKEN")
        .expect("token row");
    assert!(sensitive.sensitive);
    assert!(sensitive.value.is_empty());

    // The persisted row must not carry the key anywhere.
    let rendered = serde_json::to_string(&record.config).expect("json");
    assert!(
        !rendered.contains("sk-super-secret-gateway-key"),
        "the key must never reach the control-plane row"
    );

    // It lives in the 0600 env blob instead.
    let blob = harness
        .service
        .credential_store()
        .read_env_secrets(&record.config.instance_id)
        .expect("read")
        .expect("blob");
    let secrets = crate::env_secrets::decode(Some(&blob));
    assert_eq!(
        secrets.get("ANTHROPIC_AUTH_TOKEN").map(String::as_str),
        Some("sk-super-secret-gateway-key")
    );
}

#[tokio::test]
async fn a_codex_gateway_instance_writes_its_provider_block_into_its_own_overlay() {
    let harness = TestService::new().await;
    let native = harness.anchors.home.join(".codex").join("config.toml");
    std::fs::create_dir_all(native.parent().expect("parent")).expect("dir");
    std::fs::write(&native, "model = \"gpt-5\"\n").expect("write");
    let before = std::fs::read(&native).expect("read");

    let mut req = request("openai-responses-compatible", DriverKind::Codex, "gw-codex");
    req.base_url = Some("https://gw.example.com/v1".to_string());
    let record = harness
        .service
        .create_gateway_instance(req)
        .await
        .expect("created");

    let overlay = harness
        .anchors
        .expand_opt(record.config.isolated_dir.as_ref())
        .expect("overlay");
    let config = std::fs::read_to_string(overlay.join("config.toml")).expect("overlay config");
    assert!(config.contains("[model_providers.\"custom:gw-codex\"]"));
    assert!(config.contains("requires_openai_auth = false"));

    let after = std::fs::read(&native).expect("read");
    assert_eq!(
        before, after,
        "the user's own ~/.codex/config.toml must never be modified"
    );
}

#[tokio::test]
async fn an_unknown_template_is_refused() {
    let harness = TestService::new().await;
    let error = harness
        .service
        .create_gateway_instance(request("nope", DriverKind::Claude, "x"))
        .await
        .expect_err("must refuse");
    assert!(error.to_string().contains("unknown gateway template"));
}

#[tokio::test]
async fn a_failed_create_leaves_no_orphan_secret_blob() {
    let harness = TestService::new().await;
    let id = ProviderInstanceId::parse("taken").expect("id");
    harness
        .service
        .create_instance(
            {
                let mut config =
                    agent_contracts::ProviderInstanceConfig::new(id.clone(), DriverKind::Claude);
                config.display_name = Some("taken".to_string());
                config
            },
            None,
        )
        .await
        .expect("seed");

    let error = harness
        .service
        .create_gateway_instance(request("deepseek", DriverKind::Claude, "taken"))
        .await
        .expect_err("duplicate id must fail");
    assert!(error.to_string().contains("taken"));
    assert!(harness
        .service
        .credential_store()
        .read_env_secrets(&id)
        .expect("read")
        .is_none());
}

#[tokio::test]
async fn a_claude_gateway_instance_disables_the_official_only_websearch() {
    let harness = TestService::new().await;
    let record = harness
        .service
        .create_gateway_instance(request("kimi-for-coding", DriverKind::Claude, "kimi"))
        .await
        .expect("created");
    assert_eq!(
        record.config.launch_args,
        vec!["--disallowedTools".to_string(), "WebSearch".to_string()]
    );
    assert_eq!(
        record.config.driver_config,
        Some(json!({ "route": "local" }))
    );
}
