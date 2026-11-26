use std::fs;

use super::AcpRegistry;

#[test]
fn builtin_catalog_lists_known_agents() {
    let registry = AcpRegistry::builtin();
    assert!(registry.agents.len() >= 5);
    let opencode = registry.agent("opencode").expect("opencode");
    assert_eq!(opencode.name, "OpenCode");
    assert!(registry
        .catalog()
        .windows(2)
        .all(|pair| pair[0].name <= pair[1].name));
    assert!(registry.agent("does-not-exist").is_none());
}

#[test]
fn resolves_npx_distribution_without_installing() {
    let registry = AcpRegistry::builtin();
    let launch = registry
        .resolve("gemini", std::path::Path::new("/tmp"))
        .expect("gemini resolves");
    assert_eq!(launch.program, "npx");
    assert_eq!(launch.args[0], "-y");
    assert_eq!(launch.args[1], "@google/gemini-cli@0.71.1");
    assert_eq!(launch.args[2], "--acp");
    assert!(launch.env.is_empty());
}

#[test]
fn unknown_agent_is_rejected() {
    let error = AcpRegistry::builtin()
        .resolve("nope", std::path::Path::new("/tmp"))
        .expect_err("unknown registry id");
    assert!(error.to_string().contains("is unknown"));
}

#[test]
fn binary_distribution_reports_missing_install() {
    let error = AcpRegistry::builtin()
        .resolve("opencode", std::path::Path::new("/tmp/definitely-missing"))
        .expect_err("binary not installed");
    assert!(matches!(
        error,
        agent_contracts::ProviderError::RuntimeUnavailable { .. }
    ));
    assert!(error.to_string().contains("install it from"));
}

#[test]
fn binary_distribution_resolves_when_installed() {
    let root = tempfile::tempdir().expect("root");
    let binary = root
        .path()
        .join("registry")
        .join("opencode")
        .join("opencode");
    fs::create_dir_all(binary.parent().expect("parent")).expect("dirs");
    fs::write(&binary, b"#!/bin/sh\n").expect("binary");
    let launch = AcpRegistry::builtin()
        .resolve("opencode", root.path())
        .expect("installed binary");
    assert_eq!(launch.program, binary.to_string_lossy());
    assert_eq!(launch.args, vec!["acp".to_string()]);
}

#[test]
fn parses_downloaded_snapshot_shape() {
    let registry = AcpRegistry::from_json(
        r#"{
            "version": "1.0.0",
            "agents": [{
                "id": "custom-agent",
                "name": "Custom",
                "version": "1.2.3",
                "description": "custom",
                "distribution": {
                    "uvx": {"package": "custom-acp==1.2.3", "args": ["--stdio"]}
                }
            }]
        }"#,
    )
    .expect("registry");
    let launch = registry
        .resolve("custom-agent", std::path::Path::new("/tmp"))
        .expect("uvx");
    assert_eq!(launch.program, "uvx");
    assert_eq!(
        launch.args,
        vec!["custom-acp==1.2.3".to_string(), "--stdio".to_string()]
    );
}

#[test]
fn rejects_malformed_snapshot() {
    assert!(AcpRegistry::from_json("{").is_err());
}

#[test]
fn platform_key_is_known() {
    assert!(!super::platform_key().is_empty());
}
