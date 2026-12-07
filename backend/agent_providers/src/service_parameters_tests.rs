use agent_contracts::{DriverKind, InstanceModelPreferences, PortablePath, ProviderInstanceId};
use serde_json::json;

use super::{validate_driver_config, validate_env_identifier, EnvVarInput, RuntimeParamsPatch};
use crate::test_support::TestService;

fn id(raw: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(raw).expect("valid id")
}

#[tokio::test]
async fn runtime_params_patch_preserves_untouched_identity_fields() {
    let ts = TestService::new().await;
    let mut config = ts.instance_config("claude-work", DriverKind::Claude);
    config.account_identifier = Some("me@example.com".to_string());
    config.isolated_dir = Some(PortablePath::parse("~/claude-work").expect("anchor"));
    config.auth_method = Some("oauth".to_string());
    ts.service
        .create_instance(config, None)
        .await
        .expect("create");

    let outcome = ts
        .service
        .set_instance_runtime_params(
            &id("claude-work"),
            RuntimeParamsPatch {
                binary_override_path: Some(
                    PortablePath::parse(
                        std::env::current_exe()
                            .expect("current exe")
                            .to_string_lossy()
                            .as_ref(),
                    )
                    .expect("path"),
                ),
                launch_args: vec!["--debug".to_string()],
                default_model: Some("opus".to_string()),
                driver_config_merge: Some(json!({"autoCompactAfter": 200_000})),
            },
        )
        .await
        .expect("patch");

    let stored = ts
        .service
        .get_instance(&id("claude-work"))
        .await
        .expect("get");
    assert_eq!(
        stored.config.account_identifier.as_deref(),
        Some("me@example.com")
    );
    assert_eq!(stored.config.auth_method.as_deref(), Some("oauth"));
    assert!(stored.config.isolated_dir.is_some());
    assert_eq!(stored.config.launch_args, vec!["--debug".to_string()]);
    assert_eq!(stored.config.default_model.as_deref(), Some("opus"));
    assert_eq!(
        stored
            .config
            .driver_config
            .as_ref()
            .and_then(|value| value.get("autoCompactAfter")),
        Some(&json!(200_000))
    );
    assert!(outcome.binary_override_path_exists);
}

#[tokio::test]
async fn missing_binary_override_is_persisted_with_exists_false() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(ts.instance_config("codex-work", DriverKind::Codex), None)
        .await
        .expect("create");

    let outcome = ts
        .service
        .set_instance_runtime_params(
            &id("codex-work"),
            RuntimeParamsPatch {
                binary_override_path: Some(
                    PortablePath::parse("/definitely/not/here/codex").expect("path"),
                ),
                ..RuntimeParamsPatch::default()
            },
        )
        .await
        .expect("patch");
    assert!(!outcome.binary_override_path_exists);
    assert!(outcome.record.config.binary_override_path.is_some());
}

#[tokio::test]
async fn driver_config_merge_deletes_keys_with_null() {
    let ts = TestService::new().await;
    let mut config = ts.instance_config("antigravity", DriverKind::Antigravity);
    config.driver_config = Some(json!({"gcp_project": "old", "gcp_location": "us"}));
    ts.service
        .create_instance(config, None)
        .await
        .expect("create");

    let outcome = ts
        .service
        .set_instance_runtime_params(
            &id("antigravity"),
            RuntimeParamsPatch {
                driver_config_merge: Some(json!({
                    "gcp_project": "new",
                    "gcp_location": null
                })),
                ..RuntimeParamsPatch::default()
            },
        )
        .await
        .expect("patch");
    let driver_config = outcome.record.config.driver_config.expect("config");
    assert_eq!(driver_config.get("gcp_project"), Some(&json!("new")));
    assert!(driver_config.get("gcp_location").is_none());
}

#[tokio::test]
async fn sensitive_env_never_returns_plaintext_and_reaches_effective_config() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(ts.instance_config("opencode", DriverKind::GenericAcp), None)
        .await
        .expect("create");

    let record = ts
        .service
        .set_instance_env_vars(
            &id("opencode"),
            vec![
                EnvVarInput {
                    name: "OPENAI_API_KEY".to_string(),
                    value: "sk-secret-value".to_string(),
                    sensitive: true,
                },
                EnvVarInput {
                    name: "OPENAI_BASE_URL".to_string(),
                    value: "https://example.test".to_string(),
                    sensitive: false,
                },
            ],
        )
        .await
        .expect("env");

    let sensitive = record
        .config
        .env_overrides
        .iter()
        .find(|v| v.name == "OPENAI_API_KEY")
        .expect("row");
    assert!(sensitive.sensitive);
    assert!(
        sensitive.value.is_empty(),
        "stored config must not hold the plaintext"
    );
    assert_eq!(sensitive.secret_ref.as_deref(), Some("OPENAI_API_KEY"));
    assert_eq!(
        record
            .config
            .env_overrides
            .iter()
            .find(|v| v.name == "OPENAI_BASE_URL")
            .map(|v| v.value.clone())
            .as_deref(),
        Some("https://example.test")
    );

    let names = ts
        .service
        .sensitive_env_names(&id("opencode"))
        .expect("names");
    assert!(names.contains("OPENAI_API_KEY"));

    let effective = ts
        .service
        .effective_instance_config(&ts.service.get_instance(&id("opencode")).await.expect("get"))
        .await
        .expect("effective");
    assert_eq!(
        effective
            .env_overrides
            .iter()
            .find(|v| v.name == "OPENAI_API_KEY")
            .map(|v| v.value.clone())
            .as_deref(),
        Some("sk-secret-value")
    );
}

#[tokio::test]
async fn resaving_a_sensitive_row_with_empty_value_keeps_the_secret() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(ts.instance_config("kiro", DriverKind::GenericAcp), None)
        .await
        .expect("create");
    ts.service
        .set_instance_env_vars(
            &id("kiro"),
            vec![EnvVarInput {
                name: "KIRO_TOKEN".to_string(),
                value: "abc".to_string(),
                sensitive: true,
            }],
        )
        .await
        .expect("first save");

    // A second save from a form that never re-typed the value.
    ts.service
        .set_instance_env_vars(
            &id("kiro"),
            vec![EnvVarInput {
                name: "KIRO_TOKEN".to_string(),
                value: String::new(),
                sensitive: true,
            }],
        )
        .await
        .expect("second save");

    let effective = ts
        .service
        .effective_instance_config(&ts.service.get_instance(&id("kiro")).await.expect("get"))
        .await
        .expect("effective");
    assert_eq!(
        effective
            .env_overrides
            .iter()
            .find(|v| v.name == "KIRO_TOKEN")
            .map(|v| v.value.clone())
            .as_deref(),
        Some("abc")
    );
}

#[tokio::test]
async fn invalid_env_identifier_is_rejected() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(ts.instance_config("kiro", DriverKind::GenericAcp), None)
        .await
        .expect("create");
    let error = ts
        .service
        .set_instance_env_vars(
            &id("kiro"),
            vec![EnvVarInput {
                name: "FOO BAR".to_string(),
                value: "x".to_string(),
                sensitive: false,
            }],
        )
        .await
        .expect_err("invalid identifier");
    assert!(error.user_message().contains("FOO BAR"));
}

#[tokio::test]
async fn sign_out_keeps_sensitive_env_blob_but_delete_instance_removes_it() {
    let ts = TestService::new().await;
    let mut config = ts.instance_config("opencode", DriverKind::GenericAcp);
    config.driver_config = Some(json!({"agent": "opencode"}));
    ts.service
        .create_instance(config, None)
        .await
        .expect("create");
    ts.service
        .set_instance_env_vars(
            &id("opencode"),
            vec![EnvVarInput {
                name: "OPENAI_API_KEY".to_string(),
                value: "sk".to_string(),
                sensitive: true,
            }],
        )
        .await
        .expect("env");
    let env_path = ts.paths.credentials_dir.join("opencode.env.json");
    assert!(env_path.is_file());

    ts.service
        .sign_out_instance(&id("opencode"))
        .await
        .expect("sign out");
    assert!(
        env_path.is_file(),
        "signing out must not destroy runtime env secrets"
    );

    ts.service
        .delete_instance(&id("opencode"))
        .await
        .expect("delete");
    assert!(!env_path.exists());
}

#[tokio::test]
async fn model_preferences_roundtrip_and_normalize() {
    let ts = TestService::new().await;
    ts.service
        .create_instance(ts.instance_config("claude", DriverKind::Claude), None)
        .await
        .expect("create");
    let stored = ts
        .service
        .set_model_preferences(
            &id("claude"),
            InstanceModelPreferences {
                models: vec![
                    agent_contracts::ModelPreference {
                        slug: "opus".to_string(),
                        favorite: true,
                        hidden: false,
                    },
                    agent_contracts::ModelPreference {
                        slug: " ".to_string(),
                        favorite: true,
                        hidden: false,
                    },
                ],
            },
        )
        .await
        .expect("set");
    assert_eq!(stored.models.len(), 1);
    assert_eq!(stored.models[0].slug, "opus");
    let read = ts
        .service
        .model_preferences(&id("claude"))
        .await
        .expect("read");
    assert_eq!(read, stored);
}

#[test]
fn env_identifier_rule_is_the_contract_rule() {
    for name in [
        "PATH", "_private", "A1", "1A", "FOO BAR", "FOO=BAR", "", "ÜBER",
    ] {
        assert_eq!(
            agent_contracts::is_valid_env_var_name(name),
            validate_env_identifier(name).is_ok(),
            "service and contract must accept exactly the same names: {name:?}"
        );
    }
}

#[test]
fn driver_config_validation_enforces_compact_bounds_and_preferences() {
    assert!(validate_driver_config(
        &DriverKind::Claude,
        Some(&json!({"autoCompactAfter": 99_999}))
    )
    .is_err());
    assert!(validate_driver_config(
        &DriverKind::Claude,
        Some(&json!({"autoCompactAfter": 100_000, "compactIdleThreads": "auto"}))
    )
    .is_ok());
    assert!(validate_driver_config(
        &DriverKind::GenericAcp,
        Some(&json!({"distributionPreference": "yarn"}))
    )
    .is_err());
    assert!(validate_driver_config(
        &DriverKind::GenericAcp,
        Some(&json!({"distributionPreference": "npx"}))
    )
    .is_ok());
}
