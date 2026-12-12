use agent_contracts::{DriverKind, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId};

use super::{parse_instance_config, resolve_launch, GenericAcpConfig};
use crate::drivers::generic_acp::registry::AcpRegistry;
use crate::sandbox::{plan_layout, SandboxPlan};

fn instance(driver_config: serde_json::Value) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("generic-one").expect("instance"),
        DriverKind::GenericAcp,
    );
    config.driver_config = Some(driver_config);
    config
}

fn plan() -> (tempfile::TempDir, SandboxPlan) {
    let root = tempfile::tempdir().expect("root");
    let config = instance(serde_json::json!({"command": "true"}));
    let plan = plan_layout(
        root.path(),
        &config.instance_id,
        crate::sandbox::SandboxLayout::AuthOverlay,
        None,
        None,
    );
    (root, plan)
}

#[test]
fn requires_driver_config() {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("generic-one").expect("instance"),
        DriverKind::GenericAcp,
    );
    config.driver_config = None;
    assert!(parse_instance_config(&config).is_err());
}

#[test]
fn rejects_agent_and_command_together() {
    let config = instance(serde_json::json!({"agent": "opencode", "command": "opencode"}));
    assert!(parse_instance_config(&config).is_err());
}

#[test]
fn rejects_empty_command() {
    let config = instance(serde_json::json!({"command": "   "}));
    assert!(parse_instance_config(&config).is_err());
}

#[test]
fn rejects_wrong_driver() {
    let mut config = instance(serde_json::json!({"command": "true"}));
    config.driver = DriverKind::Codex;
    let error = parse_instance_config(&config).expect_err("wrong driver");
    assert!(error
        .to_string()
        .contains("not served by the generic ACP driver"));
}

#[test]
fn resolves_custom_command_with_ordered_arguments() {
    let mut config = instance(serde_json::json!({
        "command": "my-agent",
        "args": ["--extra"],
        "env": {"AGENT_MODE": "strict"}
    }));
    config.launch_args = vec!["--base".to_string()];
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert_eq!(launch.program, "my-agent");
    assert_eq!(
        launch.args,
        vec!["--base".to_string(), "--extra".to_string()]
    );
    assert_eq!(
        launch.env.get("AGENT_MODE").map(String::as_str),
        Some("strict")
    );
}

#[test]
fn resolves_registry_agent() {
    let config = instance(serde_json::json!({"agent": "gemini"}));
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert_eq!(launch.program, "npx");
    assert!(launch.args.iter().any(|arg| arg.contains("gemini-cli")));
}

#[test]
fn binary_override_wins_and_expands_anchors() {
    let mut config = instance(serde_json::json!({"agent": "gemini"}));
    config.binary_override_path =
        Some(agent_contracts::PortablePath::parse("@config/bin/agent").expect("path"));
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert_eq!(
        launch.program,
        plan.config().join("bin/agent").to_string_lossy()
    );
}

#[test]
fn home_anchor_expands_into_isolated_home() {
    let mut config = instance(serde_json::json!({"command": "~/.local/bin/agent"}));
    config.binary_override_path = None;
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert_eq!(
        launch.program,
        plan.home().join(".local/bin/agent").to_string_lossy()
    );
}

#[test]
fn instance_env_overrides_are_available_to_parsing() {
    let config = instance(serde_json::json!({"command": "agent"}));
    let parsed: GenericAcpConfig = parse_instance_config(&config).expect("parse");
    assert_eq!(parsed.command.as_deref(), Some("agent"));
    assert!(parsed.env.is_empty());
}

#[test]
fn empty_resolved_program_is_rejected() {
    let config = instance(serde_json::json!({"agent": "gemini"}));
    let parsed = GenericAcpConfig {
        agent: None,
        command: Some(String::new()),
        args: Vec::new(),
        env: Default::default(),
        distribution_preference: None,
        auth_method: None,
    };
    let (_root, plan) = plan();
    assert!(resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).is_err());
}

#[test]
fn env_overrides_list_is_untouched_by_launch_resolution() {
    let mut config = instance(serde_json::json!({"command": "agent"}));
    config.env_overrides = vec![ProviderEnvVar {
        name: "TOKEN".to_string(),
        value: String::new(),
        sensitive: true,
        secret_ref: Some("vault/token".to_string()),
    }];
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert!(!launch.env.contains_key("TOKEN"));
}

#[test]
fn binary_override_allows_non_builtin_registry_agent() {
    let mut config = instance(serde_json::json!({ "agent": "unknown-market-agent" }));
    config.binary_override_path =
        Some(agent_contracts::PortablePath::parse("/opt/custom/market-agent").expect("path"));
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert_eq!(launch.program, "/opt/custom/market-agent");
}

#[test]
fn new_driver_config_keys_do_not_trip_deny_unknown_fields() {
    // A saved detail-panel payload must still parse; otherwise "save succeeds,
    // launch fails" — the exact failure mode `deny_unknown_fields` produces.
    let config = instance(serde_json::json!({
        "agent": "gemini",
        "distributionPreference": "npx",
        "authMethod": "oauth"
    }));
    let parsed = parse_instance_config(&config).expect("parse");
    assert_eq!(parsed.distribution_preference.as_deref(), Some("npx"));
    assert_eq!(parsed.auth_method.as_deref(), Some("oauth"));
}

#[test]
fn auth_method_reaches_the_child_environment() {
    let config = instance(serde_json::json!({
        "command": "my-agent",
        "authMethod": "api_key"
    }));
    let parsed = parse_instance_config(&config).expect("parse");
    let (_root, plan) = plan();
    let launch = resolve_launch(&config, &parsed, &AcpRegistry::builtin(), &plan).expect("launch");
    assert_eq!(
        launch
            .env
            .get("ASSETIWEAVE_ACP_AUTH_METHOD")
            .map(String::as_str),
        Some("api_key")
    );
}

#[test]
fn unknown_distribution_preference_is_rejected_at_parse_time() {
    let config = instance(serde_json::json!({
        "agent": "gemini",
        "distributionPreference": "yarn"
    }));
    assert!(parse_instance_config(&config).is_err());
}
