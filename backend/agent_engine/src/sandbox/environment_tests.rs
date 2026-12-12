use std::collections::BTreeMap;

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
};

use super::{build_child_environment, is_safe_inherited, is_sensitive_name};
use crate::sandbox::{plan_layout, SandboxLayout};

fn config() -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse("alpha").expect("instance"),
        DriverKind::GenericAcp,
    )
}

fn overlay_plan() -> crate::sandbox::SandboxPlan {
    plan_layout(
        tempfile::tempdir().expect("root").path(),
        &ProviderInstanceId::parse("alpha").expect("instance"),
        SandboxLayout::AuthOverlay,
        Some(std::path::Path::new("/Users/host")),
        None,
    )
}

fn isolated_plan() -> crate::sandbox::SandboxPlan {
    plan_layout(
        tempfile::tempdir().expect("root").path(),
        &ProviderInstanceId::parse("alpha").expect("instance"),
        SandboxLayout::IsolatedData,
        Some(std::path::Path::new("/Users/host")),
        Some(std::path::Path::new("/Users/host/.config")),
    )
}

fn native_plan() -> crate::sandbox::SandboxPlan {
    plan_layout(
        tempfile::tempdir().expect("root").path(),
        &ProviderInstanceId::parse("alpha").expect("instance"),
        SandboxLayout::NativePrimary,
        Some(std::path::Path::new("/Users/host")),
        None,
    )
}

fn host_env() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("LANG".to_string(), "en_US.UTF-8".to_string()),
        ("LC_ALL".to_string(), "en_US.UTF-8".to_string()),
        ("HOME".to_string(), "/Users/host".to_string()),
        ("OPENAI_API_KEY".to_string(), "sk-host".to_string()),
        ("ANTHROPIC_AUTH_TOKEN".to_string(), "host-token".to_string()),
        ("GITHUB_TOKEN".to_string(), "gh-token".to_string()),
        (
            "HTTP_PROXY".to_string(),
            "http://host-proxy:8080".to_string(),
        ),
        ("CODEX_HOME".to_string(), "/Users/host/.codex".to_string()),
        ("LD_LIBRARY_PATH".to_string(), "/host/lib".to_string()),
        (
            "NODE_OPTIONS".to_string(),
            "--max-old-space-size=4096".to_string(),
        ),
        (
            "SSH_AUTH_SOCK".to_string(),
            "/tmp/ssh-agent.sock".to_string(),
        ),
        ("CLAUDECODE".to_string(), "1".to_string()),
        (
            "CLAUDE_CODE_SESSION_ID".to_string(),
            "parent-session".to_string(),
        ),
        ("ANTIGRAVITY_AGENT".to_string(), "1".to_string()),
        ("AGY_ACP_FORCE_FILE_STORAGE".to_string(), "1".to_string()),
        ("T3CODE_THREAD_ID".to_string(), "thread-1".to_string()),
    ])
}

#[test]
fn strips_only_cross_provider_credentials_and_parent_session_markers() {
    let env = build_child_environment(&host_env(), &config(), &overlay_plan());
    for name in [
        "OPENAI_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "GITHUB_TOKEN",
        "CLAUDECODE",
        "CLAUDE_CODE_SESSION_ID",
        "ANTIGRAVITY_AGENT",
        "AGY_ACP_FORCE_FILE_STORAGE",
        "T3CODE_THREAD_ID",
    ] {
        assert!(!env.contains_key(name), "{name} leaked");
    }
}

#[test]
fn inherits_the_real_host_toolchain_proxy_and_home_layout_pointers() {
    let env = build_child_environment(&host_env(), &config(), &overlay_plan());
    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(env.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
    assert_eq!(env.get("LC_ALL").map(String::as_str), Some("en_US.UTF-8"));
    assert_eq!(
        env.get("HTTP_PROXY").map(String::as_str),
        Some("http://host-proxy:8080")
    );
    assert_eq!(
        env.get("CODEX_HOME").map(String::as_str),
        Some("/Users/host/.codex")
    );
    assert_eq!(
        env.get("LD_LIBRARY_PATH").map(String::as_str),
        Some("/host/lib")
    );
    assert_eq!(
        env.get("NODE_OPTIONS").map(String::as_str),
        Some("--max-old-space-size=4096")
    );
    assert_eq!(
        env.get("SSH_AUTH_SOCK").map(String::as_str),
        Some("/tmp/ssh-agent.sock")
    );
}

#[test]
fn auth_overlay_keeps_the_real_host_home_and_xdg_roots() {
    let env = build_child_environment(&host_env(), &config(), &overlay_plan());
    assert_eq!(env.get("HOME").map(String::as_str), Some("/Users/host"));
    for name in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "TMPDIR",
    ] {
        assert!(!env.contains_key(name), "{name} must stay native");
    }
    assert_eq!(
        env.get("ASSETIWEAVE_INSTANCE_ID").map(String::as_str),
        Some("alpha")
    );
    assert_eq!(
        env.get("ASSETIWEAVE_STORAGE_LAYOUT").map(String::as_str),
        Some("auth_overlay")
    );
}

#[test]
fn isolated_data_redirects_only_the_data_root() {
    let plan = isolated_plan();
    let env = build_child_environment(&host_env(), &config(), &plan);
    assert_eq!(env.get("HOME").map(String::as_str), Some("/Users/host"));
    assert_eq!(
        env.get("XDG_CONFIG_HOME").expect("config"),
        "/Users/host/.config"
    );
    assert_eq!(
        env.get("XDG_DATA_HOME").expect("data"),
        plan.data().to_string_lossy().as_ref()
    );
    assert!(!env.contains_key("XDG_CACHE_HOME"));
    assert_eq!(
        env.get("ASSETIWEAVE_STORAGE_LAYOUT").map(String::as_str),
        Some("isolated_data")
    );
}

#[test]
fn native_primary_layout_keeps_the_real_host_home() {
    let env = build_child_environment(&host_env(), &config(), &native_plan());
    assert_eq!(env.get("HOME").map(String::as_str), Some("/Users/host"));
    assert_eq!(
        env.get("ASSETIWEAVE_STORAGE_LAYOUT").map(String::as_str),
        Some("native_primary")
    );
    assert!(
        !env.contains_key("XDG_CONFIG_HOME"),
        "native primary must not redirect the shared XDG root"
    );
}

#[test]
fn explicit_instance_override_wins_over_host_credential() {
    let mut config = config();
    config.env_overrides.push(ProviderEnvVar {
        name: "OPENAI_API_KEY".to_string(),
        value: "sk-instance".to_string(),
        sensitive: true,
        secret_ref: None,
    });
    let env = build_child_environment(&host_env(), &config, &overlay_plan());
    assert_eq!(
        env.get("OPENAI_API_KEY").map(String::as_str),
        Some("sk-instance")
    );
}

#[test]
fn unresolved_secret_reference_is_not_exported() {
    let mut config = config();
    config.env_overrides.push(ProviderEnvVar {
        name: "OPENAI_API_KEY".to_string(),
        value: String::new(),
        sensitive: true,
        secret_ref: Some("provider/openai".to_string()),
    });
    let env = build_child_environment(&host_env(), &config, &overlay_plan());
    assert!(!env.contains_key("OPENAI_API_KEY"));
}

#[test]
fn tilde_in_override_expands_to_the_host_home() {
    let plan = overlay_plan();
    let mut config = config();
    config.env_overrides.push(ProviderEnvVar {
        name: "MY_CONFIG".to_string(),
        value: "~/config.json".to_string(),
        sensitive: false,
        secret_ref: None,
    });
    let env = build_child_environment(&BTreeMap::new(), &config, &plan);
    assert_eq!(
        env.get("MY_CONFIG").expect("MY_CONFIG"),
        &plan
            .home()
            .join("config.json")
            .to_string_lossy()
            .into_owned()
    );
}

#[test]
fn sensitive_name_detection_covers_cross_provider_credentials_only() {
    for name in [
        "OPENAI_API_KEY",
        "AWS_SECRET_ACCESS_KEY",
        "GITHUB_TOKEN",
        "AZURE_CLIENT_SECRET",
        "CODEX_THREAD_ID",
    ] {
        assert!(is_sensitive_name(name), "{name} should be sensitive");
    }
    for name in [
        "PATH",
        "HOME",
        "XDG_CONFIG_HOME",
        "TMPDIR",
        "CODEX_HOME",
        "CLAUDE_CONFIG_DIR",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "LD_LIBRARY_PATH",
        "DYLD_LIBRARY_PATH",
        "NODE_PATH",
        "PYTHONPATH",
        "SSH_AUTH_SOCK",
    ] {
        assert!(
            !is_sensitive_name(name),
            "{name} must be inherited from the host"
        );
    }
    assert!(is_safe_inherited("LC_CTYPE"));
}

#[test]
fn portable_path_configuration_is_accepted() {
    let mut config = config();
    config.isolated_dir =
        Some(PortablePath::parse("~/.assetiweave/instances/alpha").expect("path"));
    let env = build_child_environment(&host_env(), &config, &overlay_plan());
    assert!(!env.contains_key("OPENAI_API_KEY"));
}
