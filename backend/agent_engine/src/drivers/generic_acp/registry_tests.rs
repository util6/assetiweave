use std::fs;

use super::{AcpRegistry, DistributionPreference};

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
        .resolve(
            "gemini",
            std::path::Path::new("/tmp"),
            DistributionPreference::Auto,
        )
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
        .resolve(
            "nope",
            std::path::Path::new("/tmp"),
            DistributionPreference::Auto,
        )
        .expect_err("unknown registry id");
    assert!(error.to_string().contains("is unknown"));
}

#[test]
fn binary_distribution_reports_missing_install() {
    let error = AcpRegistry::builtin()
        .resolve(
            "opencode",
            std::path::Path::new("/tmp/definitely-missing"),
            DistributionPreference::Auto,
        )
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
        .resolve("opencode", root.path(), DistributionPreference::Auto)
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
        .resolve(
            "custom-agent",
            std::path::Path::new("/tmp"),
            DistributionPreference::Auto,
        )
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

#[test]
fn explicit_npx_preference_skips_binary_distribution() {
    let error = AcpRegistry::builtin()
        .resolve(
            "opencode",
            std::path::Path::new("/tmp/definitely-missing"),
            DistributionPreference::Npx,
        )
        .expect_err("opencode only ships a binary");
    assert!(error.to_string().contains("npx"));
}

#[test]
fn explicit_binary_preference_skips_npx_distribution() {
    let error = AcpRegistry::builtin()
        .resolve(
            "gemini",
            std::path::Path::new("/tmp"),
            DistributionPreference::Binary,
        )
        .expect_err("gemini only ships npx");
    assert!(error.to_string().contains("binary"));
}

#[test]
fn parse_rejects_unknown_distribution_preference() {
    assert!(DistributionPreference::parse(Some("yarn")).is_err());
    assert_eq!(
        DistributionPreference::parse(None).expect("auto"),
        DistributionPreference::Auto
    );
    assert_eq!(
        DistributionPreference::parse(Some("npx")).expect("npx"),
        DistributionPreference::Npx
    );
}
