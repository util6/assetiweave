use std::path::Path;

use agent_contracts::{
    DriverKind, ModelSelection, PortablePath, ProviderAdapter, ProviderInstanceConfig,
    ProviderInstanceId, SelectionTransitionRequest, SelectionTransitionStrategy,
};

use super::*;
use crate::drivers::codex::home::resolve_codex_home_layout;

fn config(shared: &Path, isolated: &Path) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("codex-work").expect("instance"),
        DriverKind::Codex,
    );
    config.shared_home_dir = Some(PortablePath::parse(shared.to_string_lossy()).expect("shared"));
    config.isolated_dir = Some(PortablePath::parse(isolated.to_string_lossy()).expect("isolated"));
    config
}

fn selection(model: &str) -> ModelSelection {
    ModelSelection {
        instance_id: ProviderInstanceId::parse("codex-work").expect("instance"),
        model: model.to_string(),
        options: Default::default(),
    }
}

#[tokio::test]
async fn capabilities_are_honest_about_rollback_and_plan_mode() {
    let driver = CodexDriver::with_host_home("/tmp");
    let capabilities = driver
        .capabilities(&config(Path::new("/a"), Path::new("/b")))
        .await
        .expect("capabilities");
    assert!(capabilities.supports_conversation_rollback);
    assert!(capabilities.supports_plan_mode);
    assert!(capabilities.supports_structured_questions);
    assert!(capabilities.supports_usage_query);
    assert!(capabilities.supports_active_steering);
    assert!(capabilities.native_permission_enforcement);
}

#[tokio::test]
async fn same_shared_home_switches_in_place() {
    let temp = tempfile::tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let driver = CodexDriver::with_host_home(temp.path());
    let plan = driver
        .plan_selection_transition(SelectionTransitionRequest {
            from_instance: config(&shared, &temp.path().join("work")),
            to_instance: config(&shared, &temp.path().join("personal")),
            from_selection: selection("gpt-6.1-sol"),
            to_selection: selection("gpt-6.1-sol"),
        })
        .await
        .expect("plan");
    assert_eq!(plan.strategy, SelectionTransitionStrategy::InPlace);
}

#[tokio::test]
async fn different_homes_require_portable_handoff() {
    let temp = tempfile::tempdir().expect("temp");
    let driver = CodexDriver::with_host_home(temp.path());
    let mut target = config(
        &temp.path().join("other"),
        &temp.path().join("other-shadow"),
    );
    target.instance_id = ProviderInstanceId::parse("codex-personal").expect("instance");
    let plan = driver
        .plan_selection_transition(SelectionTransitionRequest {
            from_instance: config(&temp.path().join("shared"), &temp.path().join("work")),
            to_instance: target,
            from_selection: selection("gpt-6.1-sol"),
            to_selection: selection("gpt-6.1-sol"),
        })
        .await
        .expect("plan");
    assert_eq!(plan.strategy, SelectionTransitionStrategy::PortableHandoff);
}

#[test]
fn home_resolution_matches_transition_expectations() {
    let temp = tempfile::tempdir().expect("temp");
    let shared = temp.path().join("shared");
    let layout =
        resolve_codex_home_layout(&config(&shared, &temp.path().join("work")), temp.path());
    assert_eq!(
        layout.continuation_key,
        format!("codex:home:{}", shared.display())
    );
}

#[test]
fn default_sentinel_is_not_sent_to_codex() {
    assert!(resolved_model(&selection("Default")).is_none());
    assert_eq!(
        resolved_model(&selection("gpt-6.1-sol")).as_deref(),
        Some("gpt-6.1-sol")
    );
}

#[test]
fn user_agent_version_keeps_only_the_bare_semver() {
    assert_eq!(
        parse_user_agent_version("codex_cli_rs/0.174.0 (Mac OS 27.2.1; arm64) xterm-256color"),
        Some("0.174.0".to_string())
    );
    assert_eq!(
        parse_user_agent_version("codex/0.155.0"),
        Some("0.155.0".to_string())
    );
    assert_eq!(parse_user_agent_version("no-slash"), None);
}

fn protocol_error(message: &str) -> ProviderError {
    ProviderError::Protocol {
        operation: "codex_request".to_string(),
        message: message.to_string(),
        retryable: false,
    }
}

#[test]
fn optional_account_calls_tolerate_missing_methods_but_not_auth_failures() {
    // A build/gateway that simply does not serve the method: degrade, keep the engine usable.
    assert!(!is_authentication_failure(&protocol_error(
        "Method not found"
    )));
    assert!(!is_authentication_failure(&protocol_error(
        "unknown method: account/rateLimits/read"
    )));
    assert!(!is_authentication_failure(&protocol_error(
        "workspace routing discovery timed out"
    )));
    // A signed-out account: the probe must not stay Ready.
    assert!(is_authentication_failure(&protocol_error(
        "401 Unauthorized"
    )));
    assert!(is_authentication_failure(&protocol_error(
        "not logged in; run codex login"
    )));
    assert!(is_authentication_failure(&ProviderError::AuthRequired {
        message: "codex login required".to_string(),
        requires_sign_in: true,
    }));
}

#[test]
fn auth_class_probe_failures_land_in_error_with_a_message() {
    let auth = protocol_error("Not authenticated");
    assert_eq!(probe_failure_state(&auth), ProviderHealthState::Error);
    assert!(auth.to_string().contains("Not authenticated"));
    // Explicit `AuthRequired` also lands in `Error` with `auth_status = Unauthenticated` at the
    // probe boundary so every driver shares one canonical error verdict.
    assert_eq!(
        probe_failure_state(&ProviderError::AuthRequired {
            message: "Codex CLI is not authenticated".to_string(),
            requires_sign_in: true,
        }),
        ProviderHealthState::Error
    );
}

#[test]
fn every_layout_keeps_the_host_home_and_only_injects_codex_home() {
    let temp = tempfile::tempdir().expect("temp");
    let driver = CodexDriver::with_host_home(temp.path());

    for storage_layout in [
        agent_contracts::StorageLayout::AuthOverlay,
        agent_contracts::StorageLayout::NativePrimary,
    ] {
        let mut instance = config(&temp.path().join("shared"), &temp.path().join("work"));
        instance.storage_layout = storage_layout;
        let layout = driver.layout(&instance);
        let env = driver.environment(&instance, &layout);

        // The iron law: sessions must land back in the vendor's own directories, so neither
        // HOME nor any XDG root may be rewritten under any layout. Whatever the child sees must
        // be exactly what the host exported, including a variable the host does not export.
        let host: std::collections::BTreeMap<String, String> = std::env::vars().collect();
        for name in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "TMPDIR",
        ] {
            assert_eq!(
                env.get(name),
                host.get(name),
                "{storage_layout:?} must not rewrite {name}"
            );
        }
        // Account separation is the driver's own host-specific variable, and nothing else.
        assert_eq!(
            env["CODEX_HOME"],
            layout.process_home().display().to_string(),
            "CODEX_HOME still points at this instance's Codex home"
        );
    }
}
#[test]
fn declared_env_overrides_win_over_the_sandbox_plan() {
    let temp = tempfile::tempdir().expect("temp");
    let driver = CodexDriver::with_host_home(temp.path());
    let mut isolated = config(&temp.path().join("shared"), &temp.path().join("work"));
    isolated.storage_layout = agent_contracts::StorageLayout::AuthOverlay;
    isolated.env_overrides = vec![
        agent_contracts::ProviderEnvVar {
            name: "HOME".to_string(),
            value: "~/custom-home".to_string(),
            sensitive: false,
            secret_ref: None,
        },
        agent_contracts::ProviderEnvVar {
            name: "OPENAI_BASE_URL".to_string(),
            value: "https://example.test/v1".to_string(),
            sensitive: false,
            secret_ref: None,
        },
    ];
    let env = driver.environment(&isolated, &driver.layout(&isolated));
    assert!(env["HOME"].ends_with("custom-home"));
    assert_eq!(env["OPENAI_BASE_URL"], "https://example.test/v1");
}
