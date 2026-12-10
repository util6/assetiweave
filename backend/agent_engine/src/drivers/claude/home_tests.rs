use std::{collections::HashMap, fs, path::Path};

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
};
use tempfile::tempdir;

use super::*;
use crate::drivers::claude::options::ClaudeLaunchOptions;

fn config(dir: &Path, instance: &str) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::Claude,
    );
    config.isolated_dir = Some(PortablePath::parse(dir.to_string_lossy()).expect("path"));
    config
}

fn host_env() -> HashMap<String, String> {
    HashMap::from([
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("ANTHROPIC_API_KEY".to_string(), "host-key".to_string()),
        ("CLAUDE_CONFIG_DIR".to_string(), "/host/.claude".to_string()),
        (
            "CLAUDE_CODE_SESSION_ID".to_string(),
            "host-session".to_string(),
        ),
        ("HTTPS_PROXY".to_string(), "http://proxy".to_string()),
        ("HOME".to_string(), "/Users/example".to_string()),
    ])
}

#[test]
fn instances_get_distinct_config_dirs_and_stripped_environment() {
    let temp = tempdir().expect("temp");
    let work = config(&temp.path().join("work"), "claude-work");
    let personal = config(&temp.path().join("personal"), "claude-personal");
    let work_layout = resolve_claude_home(&work, temp.path());
    let personal_layout = resolve_claude_home(&personal, temp.path());
    assert_ne!(work_layout.config_dir, personal_layout.config_dir);
    assert_ne!(
        work_layout.continuation_key,
        personal_layout.continuation_key
    );

    let env = claude_environment(&work, &work_layout, &host_env());
    assert_eq!(
        env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some(work_layout.config_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        env.get("CLAUDE_CODE_ENTRYPOINT").map(String::as_str),
        Some("assetiweave")
    );
    assert!(!env.contains_key("ANTHROPIC_API_KEY"));
    assert_eq!(
        env.get("HTTPS_PROXY").map(String::as_str),
        Some("http://proxy"),
        "the host proxy is inherited: a provider CLI must be able to reach the network"
    );
    assert!(!env.contains_key("CLAUDE_CODE_SESSION_ID"));
    assert_eq!(env.get("PATH").map(String::as_str), Some("/usr/bin"));
}

#[test]
fn instance_env_overrides_apply_after_host_stripping() {
    let temp = tempdir().expect("temp");
    let mut config = config(&temp.path().join("work"), "claude-work");
    config.env_overrides = vec![
        ProviderEnvVar {
            name: "ANTHROPIC_BASE_URL".to_string(),
            value: "http://127.0.0.1:4000".to_string(),
            sensitive: false,
            secret_ref: None,
        },
        ProviderEnvVar {
            name: "ANTHROPIC_AUTH_TOKEN".to_string(),
            value: "instance-token".to_string(),
            sensitive: true,
            secret_ref: None,
        },
    ];
    let layout = resolve_claude_home(&config, temp.path());
    let env = claude_environment(&config, &layout, &host_env());
    assert_eq!(
        env.get("ANTHROPIC_BASE_URL").map(String::as_str),
        Some("http://127.0.0.1:4000")
    );
    assert_eq!(
        env.get("ANTHROPIC_AUTH_TOKEN").map(String::as_str),
        Some("instance-token")
    );
    assert_eq!(
        claude_auth_hint(&config, &layout, &env),
        ClaudeAuthHint::ApiKey
    );
}

#[test]
fn openrouter_preset_sets_a_base_url() {
    let temp = tempdir().expect("temp");
    let mut config = config(&temp.path().join("work"), "claude-work");
    config.driver_config = Some(serde_json::json!({ "route": "openrouter" }));
    let layout = resolve_claude_home(&config, temp.path());
    assert_eq!(layout.route, ClaudeRoutePreset::OpenRouter);
    let env = claude_environment(&config, &layout, &host_env());
    assert_eq!(
        env.get("ANTHROPIC_BASE_URL").map(String::as_str),
        Some("https://openrouter.ai/api")
    );
}

#[test]
fn credential_file_marks_instance_authenticated_without_spawning() {
    let temp = tempdir().expect("temp");
    let dir = temp.path().join("work");
    fs::create_dir_all(&dir).expect("dir");
    fs::write(dir.join(".credentials.json"), "{}").expect("credentials");
    let config = config(&dir, "claude-work");
    let layout = resolve_claude_home(&config, temp.path());
    let env = claude_environment(&config, &layout, &host_env());
    assert_eq!(
        claude_auth_hint(&config, &layout, &env),
        ClaudeAuthHint::CredentialFile
    );
}

#[test]
fn launch_args_carry_resume_model_and_plan_mode() {
    let temp = tempdir().expect("temp");
    let config = config(&temp.path().join("work"), "claude-work");
    let args = claude_launch_args(ClaudeLaunchOptions {
        config: &config,
        model: Some("claude-opus-5-5"),
        resume_session: Some("session-123"),
        plan_mode: true,
        permission_mode: agent_contracts::PermissionMode::Supervised,
        ephemeral: false,
    });
    assert!(args
        .windows(2)
        .any(|pair| pair[0] == "--permission-mode" && pair[1] == "plan"));
    assert!(args
        .windows(2)
        .any(|pair| pair[0] == "--resume" && pair[1] == "session-123"));
    assert!(args
        .windows(2)
        .any(|pair| pair[0] == "--model" && pair[1] == "claude-opus-5-5"));
    assert!(args.iter().any(|arg| arg == "--include-partial-messages"));
    assert!(args.iter().any(|arg| arg == "stdio"));

    let default_args = claude_launch_args(ClaudeLaunchOptions {
        config: &config,
        model: Some("Default"),
        resume_session: None,
        plan_mode: false,
        permission_mode: agent_contracts::PermissionMode::FullAccess,
        ephemeral: false,
    });
    assert!(!default_args.iter().any(|arg| arg == "--model"));
    assert!(default_args
        .windows(2)
        .any(|pair| pair[0] == "--permission-mode" && pair[1] == "bypassPermissions"));
}

#[test]
fn same_config_dir_shares_continuation_key() {
    let temp = tempdir().expect("temp");
    let dir = temp.path().join("work");
    let first = resolve_claude_home(&config(&dir, "claude-one"), temp.path());
    let second = resolve_claude_home(&config(&dir, "claude-two"), temp.path());
    assert!(first.is_in_place_compatible_with(&second));
}

#[test]
fn compact_settings_reach_argv_and_environment() {
    let temp = tempdir().expect("temp");
    let mut config = config(&temp.path().join("work"), "claude-work");
    config.driver_config = Some(serde_json::json!({
        "autoCompactAfter": 250_000,
        "compactIdleThreads": "auto"
    }));

    let args = claude_launch_args(ClaudeLaunchOptions {
        config: &config,
        model: None,
        resume_session: None,
        plan_mode: false,
        permission_mode: agent_contracts::PermissionMode::Supervised,
        ephemeral: false,
    });
    assert!(args
        .windows(2)
        .any(|pair| pair[0] == "--autocompact" && pair[1] == "250000"));

    let layout = resolve_claude_home(&config, temp.path());
    let env = claude_environment(&config, &layout, &host_env());
    assert_eq!(
        env.get("CLAUDE_CODE_COMPACT_IDLE_THREADS")
            .map(String::as_str),
        Some("auto")
    );
}

#[test]
fn ephemeral_launch_disables_session_persistence() {
    let temp = tempdir().expect("temp");
    let config = config(temp.path(), "claude-work");
    let args = claude_launch_args(ClaudeLaunchOptions {
        config: &config,
        model: None,
        resume_session: None,
        plan_mode: false,
        permission_mode: agent_contracts::PermissionMode::Supervised,
        ephemeral: true,
    });
    assert!(
        args.iter().any(|arg| arg == "--no-session-persistence"),
        "an ephemeral Claude turn must not write a session to disk: {args:?}"
    );

    let persistent = claude_launch_args(ClaudeLaunchOptions {
        config: &config,
        model: None,
        resume_session: None,
        plan_mode: false,
        permission_mode: agent_contracts::PermissionMode::Supervised,
        ephemeral: false,
    });
    assert!(
        !persistent
            .iter()
            .any(|arg| arg == "--no-session-persistence"),
        "a persistent session must keep its resumable transcript: {persistent:?}"
    );
}
