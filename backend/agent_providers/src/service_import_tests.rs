use agent_contracts::{DriverKind, ProviderInstanceId};
use serde_json::json;

use super::*;
use crate::test_support::TestService;

const ADAPTER_ID: &str = "cockpit_tools";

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
fn claude_relay_root(root: &std::path::Path) -> std::path::PathBuf {
    let claude = root.join("claude");
    std::fs::create_dir_all(&claude).expect("dir");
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
    claude
}

/// A source root holding one account whose upstream snapshot carries no usable credential.
fn credential_less_root(root: &std::path::Path) -> std::path::PathBuf {
    let codex = root.join("codex");
    std::fs::create_dir_all(&codex).expect("dir");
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
    codex
}

/// A source root holding two independent Codex accounts.
fn two_account_root(root: &std::path::Path) -> std::path::PathBuf {
    let codex = root.join("codex");
    std::fs::create_dir_all(&codex).expect("dir");
    write_json(
        &codex.join("codex_accounts.json"),
        json!({"version":"1.0","accounts":[
            {"id":"acc_one","email":"one@example.com"},
            {"id":"acc_two","email":"two@example.com"}
        ]}),
    );
    write_json(
        &codex.join("accounts/acc_one.json"),
        json!({"id":"acc_one","email":"one@example.com","auth_mode":"chatgpt","access_token":"tok-one"}),
    );
    write_json(
        &codex.join("accounts/acc_two.json"),
        json!({"id":"acc_two","email":"two@example.com","auth_mode":"chatgpt","access_token":"tok-two"}),
    );
    codex
}

#[tokio::test]
async fn an_imported_api_key_claude_account_keeps_its_key_out_of_the_control_plane() {
    let harness = TestService::new().await;
    let root = claude_relay_root(harness.dir.path());

    let report = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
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
    let root = credential_less_root(harness.dir.path());

    let report = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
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

#[tokio::test]
async fn an_unknown_adapter_is_refused_before_anything_is_read() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());

    assert!(
        harness
            .service
            .preview_account_import("no_such_adapter", Some(&root))
            .await
            .is_err(),
        "an unknown adapter must be refused rather than silently reading nothing"
    );
    assert!(harness
        .service
        .apply_account_import_with_progress("no_such_adapter", Some(&root), None, false, None)
        .await
        .is_err());
}

#[tokio::test]
async fn only_the_ticked_candidates_are_imported() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());
    let selected = [ProviderInstanceId::parse("acc_one").expect("id")];

    let report = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), Some(&selected), false, None)
        .await
        .expect("apply");

    assert_eq!(report.imported.len(), 1);
    assert_eq!(report.imported[0].as_str(), "acc_one");

    let instances = harness.service.list_instances().await.expect("instances");
    assert!(
        instances
            .iter()
            .all(|record| record.config.instance_id.as_str() != "acc_two"),
        "a candidate the user did not tick must not be imported"
    );
}

#[tokio::test]
async fn an_import_that_asks_for_no_probe_reports_nothing_to_probe() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());

    let report = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
        .await
        .expect("apply");

    assert_eq!(report.imported.len(), 2);
    assert!(
        report.probed.is_empty(),
        "a caller that does not intend to probe must not be handed a probe list"
    );
}

#[tokio::test]
async fn an_import_that_opts_into_probing_reports_the_materialized_instances() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());

    let report = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, true, None)
        .await
        .expect("apply");

    assert_eq!(report.probed.len(), 2);
}

#[tokio::test]
async fn importing_the_same_source_twice_is_idempotent() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());

    let first = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
        .await
        .expect("first apply");
    assert_eq!(first.imported.len(), 2);

    let second = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
        .await
        .expect("second apply");
    assert!(
        second.imported.is_empty(),
        "a re-import of an unchanged source must create nothing"
    );
    assert_eq!(second.skipped, 2);

    let instances = harness.service.list_instances().await.expect("instances");
    assert_eq!(instances.len(), 2, "a re-import must not duplicate rows");
}

#[tokio::test]
async fn an_imported_account_persists_its_namespaced_provenance() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());

    harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
        .await
        .expect("apply");

    let record = harness
        .service
        .get_instance(&ProviderInstanceId::parse("acc_one").expect("id"))
        .await
        .expect("instance");
    let import_source = record.config.import_source.expect("provenance");
    let parsed = crate::account_import::parse_import_source(&import_source).expect("parses");
    assert_eq!(parsed.adapter_id, Some(ADAPTER_ID));
    assert_eq!(parsed.engine, "codex");
}

#[tokio::test]
async fn every_registered_import_source_reports_its_probe_state() {
    let harness = TestService::new().await;
    let adapters = harness.service.list_import_adapters();

    assert!(!adapters.is_empty());
    let cockpit = adapters
        .iter()
        .find(|status| status.descriptor.adapter_id == ADAPTER_ID)
        .expect("the built-in source is registered");
    assert!(
        cockpit.descriptor.capabilities.read_only,
        "an import source must never claim it may write"
    );
    assert!(!cockpit.descriptor.supported_drivers.is_empty());
    // A sandbox holds no Cockpit Tools root, so the probe must say so honestly.
    assert!(!cockpit.detected);
}

#[tokio::test]
async fn an_import_leaves_the_source_directory_byte_identical() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());
    let before = std::fs::read(root.join("accounts/acc_one.json")).expect("before");

    harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), None, false, None)
        .await
        .expect("apply");

    let after = std::fs::read(root.join("accounts/acc_one.json")).expect("after");
    assert_eq!(before, after, "an apply must never write to the source");
}

#[tokio::test]
async fn refresh_prefers_identity_over_colliding_instance_id() {
    let harness = TestService::new().await;
    let root = two_account_root(harness.dir.path());
    let colliding_id = ProviderInstanceId::parse("acc_one").expect("id");
    let renamed_id = ProviderInstanceId::parse("codex-renamed").expect("id");

    // Seed an unrelated Claude account occupying `acc_one`.
    harness
        .service
        .create_instance(
            {
                let mut config = agent_contracts::ProviderInstanceConfig::new(
                    colliding_id.clone(),
                    DriverKind::Claude,
                );
                config.account_identifier = Some("other@example.com".to_string());
                config.auth_method = Some("oauth".to_string());
                config
            },
            None,
        )
        .await
        .expect("seed claude");

    // Seed the renamed Codex account matching `acc_one`'s credential identity, with legacy
    // two-segment provenance so preview classifies it as Refreshable.
    harness
        .service
        .create_instance(
            {
                let mut config = agent_contracts::ProviderInstanceConfig::new(
                    renamed_id.clone(),
                    DriverKind::Codex,
                );
                config.account_identifier = Some("one@example.com".to_string());
                config.auth_method = Some("oauth".to_string());
                config.import_source = Some("codex:legacy".to_string());
                config.isolated_dir = Some(
                    agent_contracts::PortablePath::parse(
                        "~/.assetiweave/runtime-overlays/codex/codex-renamed",
                    )
                    .expect("overlay"),
                );
                config
            },
            None,
        )
        .await
        .expect("seed renamed codex");

    let selected = [colliding_id.clone()];
    let report = harness
        .service
        .apply_account_import_with_progress(ADAPTER_ID, Some(&root), Some(&selected), false, None)
        .await
        .expect("apply refresh");
    assert!(report.failed.is_empty(), "failures: {:?}", report.failed);
    assert!(report.imported.is_empty());
    assert_eq!(report.refreshed, vec![renamed_id.clone()]);

    let refreshed = harness
        .service
        .get_instance(&renamed_id)
        .await
        .expect("renamed instance");
    let parsed = crate::account_import::parse_import_source(
        refreshed
            .config
            .import_source
            .as_deref()
            .expect("provenance"),
    )
    .expect("parses");
    assert_eq!(parsed.adapter_id, Some(ADAPTER_ID));

    let untouched = harness
        .service
        .get_instance(&colliding_id)
        .await
        .expect("claude instance");
    assert_eq!(untouched.config.driver, DriverKind::Claude);
    assert_eq!(
        untouched.config.account_identifier.as_deref(),
        Some("other@example.com")
    );
}
