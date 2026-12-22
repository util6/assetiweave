use std::path::Path;

use agent_contracts::{
    DriverKind, ModelSelection, PortablePath, ProbeMode, ProviderAdapter, ProviderError,
    ProviderHealthState, ProviderInstanceConfig, ProviderInstanceId, SelectionTransitionRequest,
    SelectionTransitionStrategy, UsageRefreshTrigger,
};
use tempfile::tempdir;

use super::*;

fn config(dir: &Path, instance: &str) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = agent_contracts::StorageLayout::AuthOverlay;
    config.isolated_dir = Some(PortablePath::parse(dir.to_string_lossy()).expect("path"));
    config
}

/// A managed instance over an explicit native home.
fn overlay_config(native: &Path, overlay: &Path, instance: &str) -> ProviderInstanceConfig {
    let mut config = config(overlay, instance);
    config.shared_home_dir = Some(PortablePath::parse(native.to_string_lossy()).expect("native"));
    config
}

fn selection(instance: &str, model: &str) -> ModelSelection {
    ModelSelection {
        instance_id: ProviderInstanceId::parse(instance).expect("instance"),
        model: model.to_string(),
        options: Default::default(),
    }
}

#[tokio::test]
async fn capabilities_are_honest_about_unsupported_native_features() {
    let driver = ClaudeDriver::with_host_home("/tmp");
    let capabilities = driver
        .capabilities(&config(Path::new("/a"), "claude-work"))
        .await
        .expect("capabilities");
    assert!(!capabilities.supports_conversation_rollback);
    assert!(!capabilities.supports_thread_snapshot);
    assert!(!capabilities.supports_native_fork);
    assert!(!capabilities.supports_promptless_resume);
    assert!(capabilities.supports_tool_approval);
    assert!(capabilities.supports_file_read_approval);
    assert!(capabilities.supports_file_change_approval);
    assert!(capabilities.supports_structured_questions);
    assert!(capabilities.supports_native_subagents);
    assert!(capabilities.supports_background_work_wait);
    assert!(capabilities.supports_usage_query);
    assert!(capabilities.supports_active_steering);
    assert!(capabilities.supports_plan_mode);
    assert!(capabilities.native_permission_enforcement);
    assert!(capabilities
        .supported_permission_modes
        .contains(&agent_contracts::PermissionMode::FullAccess));
}

#[tokio::test]
async fn a_shared_native_home_switches_in_place_and_split_native_homes_handoff() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let driver = ClaudeDriver::with_host_home(temp.path());

    // Two overlays over ONE native home share a continuation key: they read the same
    // session store, so the running process can switch accounts in place.
    let plan = driver
        .plan_selection_transition(SelectionTransitionRequest {
            from_instance: overlay_config(&native, &temp.path().join("work"), "claude-work"),
            to_instance: overlay_config(&native, &temp.path().join("personal"), "claude-personal"),
            from_selection: selection("claude-work", "claude-opus-5-5"),
            to_selection: selection("claude-personal", "claude-opus-5-5"),
        })
        .await
        .expect("plan");
    assert_eq!(plan.strategy, SelectionTransitionStrategy::InPlace);

    // Different native homes are different session stores, so context must be handed off.
    let plan = driver
        .plan_selection_transition(SelectionTransitionRequest {
            from_instance: overlay_config(
                &temp.path().join("native-one"),
                &temp.path().join("one"),
                "claude-work",
            ),
            to_instance: overlay_config(
                &temp.path().join("native-two"),
                &temp.path().join("two"),
                "claude-personal",
            ),
            from_selection: selection("claude-work", "claude-opus-5-5"),
            to_selection: selection("claude-personal", "claude-opus-5-5"),
        })
        .await
        .expect("plan");
    assert_eq!(plan.strategy, SelectionTransitionStrategy::PortableHandoff);
}

#[tokio::test]
async fn disabled_instance_is_reported_without_spawning() {
    let temp = tempdir().expect("temp");
    let mut config = config(&temp.path().join("cfg"), "claude-work");
    config.enabled = false;
    let driver = ClaudeDriver::with_host_home(temp.path());
    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("status");
    assert!(!status.available);
    assert!(!status.installed);
    assert_eq!(status.state, ProviderHealthState::Disabled);
}

#[tokio::test]
async fn missing_binary_override_is_a_runtime_error() {
    let temp = tempdir().expect("temp");
    let mut config = config(&temp.path().join("cfg"), "claude-work");
    config.binary_override_path = Some(PortablePath::parse("/nonexistent/claude").expect("binary"));
    let driver = ClaudeDriver::with_host_home(temp.path());
    let error = driver
        .read_usage_limits_for(&config, UsageRefreshTrigger::Manual)
        .await
        .expect_err("missing binary");
    assert!(matches!(error, ProviderError::RuntimeUnavailable { .. }));
}

#[cfg(unix)]
#[tokio::test]
async fn passive_probe_reads_the_version_without_opening_a_session() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().expect("temp");
    let binary = temp.path().join("claude-fake");
    std::fs::write(&binary, "#!/bin/sh\necho 2.0.0\n").expect("script");
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("mode");

    let mut config = config(&temp.path().join("cfg"), "claude-work");
    config.binary_override_path =
        Some(PortablePath::parse(binary.to_string_lossy()).expect("binary"));
    let driver = ClaudeDriver::with_host_home(temp.path());
    let status = driver
        .probe_status(&config, ProbeMode::Passive)
        .await
        .expect("status");
    assert!(status.available);
    assert!(status.installed);
    assert_eq!(status.state, ProviderHealthState::Warning);
    assert_eq!(
        status.capabilities.probe_state,
        agent_contracts::CapabilityProbeState::Unprobed
    );
    assert_eq!(status.probed_version, None);
    assert_eq!(status.version.as_deref(), Some("2.0.0"));
    assert!(status.usage_limits.is_none());
}

#[test]
fn probe_args_include_autocompact_and_launch_args() {
    let temp = tempdir().expect("temp");
    let mut cfg = config(&temp.path().join("cfg"), "claude-work");
    cfg.launch_args = vec!["--debug".to_string(), "mcp".to_string()];
    cfg.driver_config = Some(serde_json::json!({ "autoCompactAfter": 250000 }));
    let args = ClaudeDriver::probe_args(&cfg);
    assert!(args.windows(2).any(|w| w == ["--autocompact", "250000"]));
    assert!(args.ends_with(&["--debug".to_string(), "mcp".to_string()]));
}
