use std::collections::BTreeMap;

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    StorageLayout,
};

use super::{build_child_environment, is_safe_inherited, is_sensitive_name};
use crate::sandbox::plan_layout;

fn config() -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse("alpha").expect("instance"),
        DriverKind::GenericAcp,
    )
}

fn plan() -> crate::sandbox::SandboxPlan {
    plan_layout(
        tempfile::tempdir().expect("root").path(),
        &ProviderInstanceId::parse("alpha").expect("instance"),
        StorageLayout::T3Isolated,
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
            "ASSETIWEAVE_DB_PATH".to_string(),
            "/host/app.db".to_string(),
        ),
    ])
}

#[test]
fn strips_credentials_proxies_and_config_pointers() {
    let env = build_child_environment(&host_env(), &config(), &plan());
    for name in [
        "OPENAI_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "GITHUB_TOKEN",
        "HTTP_PROXY",
        "CODEX_HOME",
        "LD_LIBRARY_PATH",
        "ASSETIWEAVE_DB_PATH",
    ] {
        assert!(!env.contains_key(name), "{name} leaked");
    }
}

#[test]
fn keeps_only_allowlisted_host_variables() {
    let env = build_child_environment(&host_env(), &config(), &plan());
    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
    assert_eq!(env.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
    assert_eq!(env.get("LC_ALL").map(String::as_str), Some("en_US.UTF-8"));
}

#[test]
fn redirects_home_and_xdg_into_isolated_plan() {
    let plan = plan();
    let env = build_child_environment(&host_env(), &config(), &plan);
    assert_eq!(
        env.get("HOME").expect("HOME"),
        &plan.home().to_string_lossy().into_owned()
    );
    assert_eq!(
        env.get("XDG_CONFIG_HOME").expect("config"),
        &plan.config().to_string_lossy().into_owned()
    );
    assert_eq!(
        env.get("ASSETIWEAVE_INSTANCE_ID").map(String::as_str),
        Some("alpha")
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
    let env = build_child_environment(&host_env(), &config, &plan());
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
    let env = build_child_environment(&host_env(), &config, &plan());
    assert!(!env.contains_key("OPENAI_API_KEY"));
}

#[test]
fn tilde_in_override_expands_to_isolated_home() {
    let plan = plan();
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
fn sensitive_name_detection_covers_common_credentials() {
    for name in [
        "OPENAI_API_KEY",
        "AWS_SECRET_ACCESS_KEY",
        "GITHUB_TOKEN",
        "CLAUDE_CONFIG_DIR",
        "http_proxy",
    ] {
        assert!(is_sensitive_name(name), "{name} should be sensitive");
    }
    assert!(!is_sensitive_name("PATH"));
    assert!(is_safe_inherited("LC_CTYPE"));
}

#[test]
fn portable_path_configuration_is_accepted() {
    let mut config = config();
    config.isolated_dir =
        Some(PortablePath::parse("~/.assetiweave/instances/alpha").expect("path"));
    let env = build_child_environment(&host_env(), &config, &plan());
    assert!(!env.contains_key("OPENAI_API_KEY"));
}
