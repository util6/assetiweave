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
