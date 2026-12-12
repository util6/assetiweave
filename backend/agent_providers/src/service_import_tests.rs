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

fn write_json(path: &std::path::Path, value: serde_json::Value) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, serde_json::to_vec_pretty(&value).expect("json")).expect("write");
}

/// A source root holding one third-party relay Claude account, as the real store writes it.
fn claude_relay_root(root: &std::path::Path) -> AccountImportSourceRoots {
    let claude = root.join("claude");
    write_json(
        &claude.join("claude_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"relay_acc","email":"relay@example.com"}]}),
    );
    write_json(
        &claude.join("accounts/relay_acc.json"),
        json!({
            "id":"relay_acc",
            "email":"relay@example.com",
            "auth_mode":"api_key",
            "api_key":"sk-imported-relay-key",
            "api_base_url":"https://relay.example.com/anthropic",
            "api_key_field":"ANTHROPIC_AUTH_TOKEN"
        }),
    );
    AccountImportSourceRoots::new(None, Some(claude), None, None)
}

/// A source root holding one account whose upstream snapshot carries no usable credential.
fn credential_less_root(root: &std::path::Path) -> AccountImportSourceRoots {
    let codex = root.join("codex");
    write_json(
        &codex.join("codex_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"hollow_acc","email":"hollow@example.com"}]}),
    );
    write_json(
        &codex.join("accounts/hollow_acc.json"),
        json!({
            "id":"hollow_acc",
            "email":"hollow@example.com",
            "auth_mode":"chatgpt",
            "refresh_token":"only-a-refresh-token"
        }),
    );
    AccountImportSourceRoots::new(Some(codex), None, None, None)
}

#[tokio::test]
async fn an_imported_api_key_claude_account_keeps_its_key_out_of_the_control_plane() {
    let harness = TestService::new().await;
    let roots = claude_relay_root(harness.dir.path());

    let report = harness
        .service
        .apply_account_import_with_progress(&roots, None)
        .await
        .expect("apply");
    assert!(
        report.failed.is_empty(),
        "an API-key Claude account must import: {:?}",
        report.failed
    );
    assert_eq!(report.imported.len(), 1);

    let record = harness
        .service
        .get_instance(&report.imported[0])
        .await
        .expect("instance");
    assert_eq!(record.config.auth_method.as_deref(), Some("api_key"));
    assert_eq!(
        record.config.gateway_template_id.as_deref(),
        Some("anthropic-compatible")
    );
    let token = record
        .config
        .env_overrides
        .iter()
        .find(|row| row.name == "ANTHROPIC_AUTH_TOKEN")
        .expect("token row");
    assert!(token.sensitive && token.value.is_empty());

    let blob = harness
        .service
        .credential_store()
        .read_env_secrets(&record.config.instance_id)
        .expect("read")
        .expect("blob");
    let secrets = crate::env_secrets::decode(Some(&blob));
    assert_eq!(
        secrets.get("ANTHROPIC_AUTH_TOKEN").map(String::as_str),
        Some("sk-imported-relay-key")
    );

    // The plaintext must not survive anywhere in the control-plane database.
    let database = std::fs::read(&harness.paths.database_path).expect("database");
    let needle = b"sk-imported-relay-key";
    assert!(
        !database
            .windows(needle.len())
            .any(|window| window == needle),
        "the API key must never reach control_plane.sqlite"
    );
}

#[tokio::test]
async fn an_account_without_a_usable_secret_is_reported_and_never_created() {
    let harness = TestService::new().await;
    let roots = credential_less_root(harness.dir.path());

    let report = harness
        .service
        .apply_account_import_with_progress(&roots, None)
        .await
        .expect("apply");
    assert_eq!(
        report.failed.len(),
        1,
        "an empty upstream must fail honestly"
    );
    assert!(report.imported.is_empty());

    let instances = harness.service.list_instances().await.expect("instances");
    assert!(
        instances
            .iter()
            .all(|record| record.config.instance_id.as_str() != "hollow-acc"),
        "a refused account must not leave a half-imported instance behind"
    );
}
