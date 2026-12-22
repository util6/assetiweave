use std::collections::BTreeMap;
use std::path::PathBuf;

use agent_contracts::{DriverKind, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId};

use super::*;
use crate::drivers::codebuddy::home::resolve_codebuddy_home_layout;

fn config(instance: &str) -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::CodeBuddy,
    )
}

fn layout(cfg: &ProviderInstanceConfig, home: &std::path::Path) -> CodeBuddyHomeLayout {
    resolve_codebuddy_home_layout(cfg, home)
}

fn with_token(mut cfg: ProviderInstanceConfig, token: &str) -> ProviderInstanceConfig {
    cfg.env_overrides.push(ProviderEnvVar {
        name: AUTH_TOKEN_VAR.to_string(),
        value: token.to_string(),
        sensitive: true,
        secret_ref: Some(AUTH_TOKEN_VAR.to_string()),
    });
    cfg
}

fn host() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("HOME".to_string(), "/Users/host".to_string()),
        (
            AUTH_TOKEN_VAR.to_string(),
            "host-token-must-never-survive".to_string(),
        ),
        ("CODEBUDDY_AUTH_TOKEN_FD".to_string(), "3".to_string()),
        ("CODEBUDDY_TOKEN_FILE".to_string(), "/tmp/token".to_string()),
        ("CODEBUDDY_CREDENTIAL_FD".to_string(), "7".to_string()),
        (
            "CODEBUDDY_AUTH_FILE_PATH".to_string(),
            "/tmp/auth".to_string(),
        ),
        (INTERNET_ENVIRONMENT_VAR.to_string(), "internal".to_string()),
    ])
}

#[test]
fn legacy_external_token_descriptors_are_stripped() {
    let cfg = config("alpha");
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));

    for name in [
        "CODEBUDDY_AUTH_TOKEN_FD",
        "CODEBUDDY_TOKEN_FILE",
        "CODEBUDDY_CREDENTIAL_FD",
        "CODEBUDDY_AUTH_FILE_PATH",
    ] {
        assert!(!env.contains_key(name), "{name} must be stripped");
    }
    assert!(is_legacy_token_file_descriptor_var("codebuddy_token_fd"));
    assert!(!is_legacy_token_file_descriptor_var("CODEBUDDY_CONFIG_DIR"));
}

#[test]
fn host_token_is_never_inherited() {
    let cfg = config("alpha");
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
    assert!(
        !env.contains_key(AUTH_TOKEN_VAR),
        "a host-exported token must never authenticate a managed instance"
    );
}

#[test]
fn instance_token_is_injected_in_memory() {
    let cfg = with_token(config("alpha"), "instance-token");
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
    assert_eq!(
        env.get(AUTH_TOKEN_VAR).map(String::as_str),
        Some("instance-token")
    );
}

#[test]
fn blank_instance_token_is_not_injected() {
    let cfg = with_token(config("alpha"), "   ");
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
    assert!(!env.contains_key(AUTH_TOKEN_VAR));
}

#[test]
fn china_region_injects_internal_endpoint() {
    let mut cfg = config("alpha");
    cfg.driver_config = Some(serde_json::json!({ "region": "china" }));
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
    assert_eq!(
        env.get(INTERNET_ENVIRONMENT_VAR).map(String::as_str),
        Some(INTERNAL_ENDPOINT)
    );
    assert_eq!(CodeBuddyRegion::from_config(&cfg), CodeBuddyRegion::China);
}

#[test]
fn top_level_china_region_injects_internal_endpoint() {
    let mut cfg = config("alpha");
    cfg.region = Some("china".to_string());
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
    assert_eq!(
        env.get(INTERNET_ENVIRONMENT_VAR).map(String::as_str),
        Some(INTERNAL_ENDPOINT)
    );
    assert_eq!(CodeBuddyRegion::from_config(&cfg), CodeBuddyRegion::China);
}

#[test]
fn non_china_region_explicitly_strips_the_endpoint_switch() {
    for region in [
        serde_json::json!({ "region": "global" }),
        serde_json::json!({}),
    ] {
        let mut cfg = config("alpha");
        cfg.driver_config = Some(region);
        let home = PathBuf::from("/Users/host");
        let mut env = host();
        apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
        assert!(
            !env.contains_key(INTERNET_ENVIRONMENT_VAR),
            "a host export must never flip an international account onto the domestic endpoint"
        );
        assert_eq!(
            CodeBuddyRegion::from_config(&cfg),
            CodeBuddyRegion::International
        );
    }
}

#[test]
fn config_dir_points_at_the_thin_overlay_never_the_native_sign_in() {
    let cfg = config("alpha");
    let home = PathBuf::from("/Users/host");
    let resolved = layout(&cfg, &home);
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &resolved);

    let config_dir = env.get(CONFIG_DIR_VAR).expect("CODEBUDDY_CONFIG_DIR");
    assert_eq!(config_dir, &resolved.overlay_dir.to_string_lossy());
    assert_ne!(config_dir, &resolved.native_config_dir.to_string_lossy());
    assert_ne!(config_dir, "/Users/host/.codebuddy");
}

#[test]
fn two_instances_get_two_overlays_and_two_tokens() {
    let home = PathBuf::from("/Users/host");
    let alpha = with_token(config("alpha"), "token-a");
    let beta = with_token(config("beta"), "token-b");

    let mut env_a = BTreeMap::new();
    apply_codebuddy_environment(&mut env_a, &alpha, &layout(&alpha, &home));
    let mut env_b = BTreeMap::new();
    apply_codebuddy_environment(&mut env_b, &beta, &layout(&beta, &home));

    assert_eq!(
        env_a.get(AUTH_TOKEN_VAR).map(String::as_str),
        Some("token-a")
    );
    assert_eq!(
        env_b.get(AUTH_TOKEN_VAR).map(String::as_str),
        Some("token-b")
    );
    assert_ne!(env_a.get(CONFIG_DIR_VAR), env_b.get(CONFIG_DIR_VAR));
}

#[test]
fn host_home_is_never_rewritten() {
    let cfg = config("alpha");
    let home = PathBuf::from("/Users/host");
    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &layout(&cfg, &home));
    assert_eq!(env.get("HOME").map(String::as_str), Some("/Users/host"));
    assert!(!env.contains_key("XDG_CONFIG_HOME"));
    assert!(!env.contains_key("XDG_DATA_HOME"));
}

#[test]
fn overlay_auth_json_token_is_used_when_env_override_is_absent() {
    let home = tempfile::tempdir().expect("home");
    let cfg = config("alpha");
    let resolved = layout(&cfg, home.path());
    std::fs::create_dir_all(&resolved.overlay_dir).expect("overlay");
    std::fs::write(
        resolved.overlay_dir.join("auth.json"),
        r#"{"access_token":"from-auth-json","region":"china"}"#,
    )
    .expect("auth.json");

    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &resolved);
    assert_eq!(
        env.get(AUTH_TOKEN_VAR).map(String::as_str),
        Some("from-auth-json")
    );
}

#[cfg(unix)]
#[test]
fn symlinked_overlay_auth_json_is_ignored() {
    let home = tempfile::tempdir().expect("home");
    let cfg = config("alpha");
    let resolved = layout(&cfg, home.path());
    std::fs::create_dir_all(&resolved.overlay_dir).expect("overlay");
    let external = home.path().join("external-auth.json");
    std::fs::write(&external, r#"{"access_token":"stolen"}"#).expect("external");
    std::os::unix::fs::symlink(&external, resolved.overlay_dir.join("auth.json")).expect("link");

    let mut env = host();
    apply_codebuddy_environment(&mut env, &cfg, &resolved);
    assert!(!env.contains_key(AUTH_TOKEN_VAR));
}

#[test]
fn direct_mode_preserves_host_login_and_config_dir() {
    let home = PathBuf::from("/Users/host");
    let mut cfg = config("codebuddy");
    cfg.storage_layout = agent_contracts::StorageLayout::NativePrimary;
    cfg.region = Some("china".to_string());
    let resolved = layout(&cfg, &home);
    let mut env = BTreeMap::from([(AUTH_TOKEN_VAR.to_string(), "host-tok".to_string())]);
    apply_codebuddy_environment(&mut env, &cfg, &resolved);
    assert_eq!(
        env.get(AUTH_TOKEN_VAR).map(String::as_str),
        Some("host-tok")
    );
    assert!(!env.contains_key(CONFIG_DIR_VAR));
    assert_eq!(
        env.get(INTERNET_ENVIRONMENT_VAR).map(String::as_str),
        Some(INTERNAL_ENDPOINT)
    );
}
