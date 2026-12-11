use std::{collections::HashMap, fs, path::Path};

use agent_contracts::{
    DriverKind, PortablePath, ProviderEnvVar, ProviderInstanceConfig, ProviderInstanceId,
    StorageLayout,
};
use tempfile::tempdir;

use super::*;
use crate::drivers::claude::options::ClaudeLaunchOptions;

fn config(dir: &Path, instance: &str) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = StorageLayout::AuthOverlay;
    config.isolated_dir = Some(PortablePath::parse(dir.to_string_lossy()).expect("path"));
    config
}

/// A managed instance whose native home is `native` and whose overlay is `overlay`.
fn overlay_config(native: &Path, overlay: &Path, instance: &str) -> ProviderInstanceConfig {
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse(instance).expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = StorageLayout::AuthOverlay;
    config.shared_home_dir = Some(PortablePath::parse(native.to_string_lossy()).expect("native"));
    config.isolated_dir = Some(PortablePath::parse(overlay.to_string_lossy()).expect("overlay"));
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
    let work_layout = resolve_claude_home(&work, temp.path()).expect("work layout");
    let personal_layout = resolve_claude_home(&personal, temp.path()).expect("personal layout");
    // Each managed account gets its own overlay directory...
    assert_ne!(work_layout.process_home(), personal_layout.process_home());
    // ...but both read the same native home, so they share a continuation key and can
    // switch accounts in place (the whole point of an auth overlay).
    assert_eq!(
        work_layout.continuation_key,
        personal_layout.continuation_key
    );
    assert_eq!(work_layout.mode, ClaudeHomeMode::AuthOverlay);

    let env = claude_environment(&work, &work_layout, &host_env());
    assert_eq!(
        env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some(work_layout.process_home().to_string_lossy().as_ref())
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
    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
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
    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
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
    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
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
fn one_native_home_shares_a_continuation_key_across_overlays() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let first = resolve_claude_home(
        &overlay_config(&native, &temp.path().join("one"), "claude-one"),
        temp.path(),
    )
    .expect("first");
    let second = resolve_claude_home(
        &overlay_config(&native, &temp.path().join("two"), "claude-two"),
        temp.path(),
    )
    .expect("second");
    assert_ne!(first.process_home(), second.process_home());
    assert!(first.is_in_place_compatible_with(&second));

    // A different native home is a different session store.
    let other = resolve_claude_home(
        &overlay_config(
            &temp.path().join("other-native"),
            &temp.path().join("three"),
            "claude-three",
        ),
        temp.path(),
    )
    .expect("other");
    assert!(!first.is_in_place_compatible_with(&other));
}

#[test]
fn the_default_overlay_anchor_is_the_ticket_path() {
    let temp = tempdir().expect("temp");
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude-work").expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = StorageLayout::AuthOverlay;
    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
    assert_eq!(
        layout.overlay_dir.as_deref(),
        Some(
            temp.path()
                .join(".assetiweave/local-data/provider-accounts/claude/claude-work")
                .as_path()
        )
    );
}

#[test]
fn native_primary_never_gets_an_overlay() {
    let temp = tempdir().expect("temp");
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude").expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = StorageLayout::NativePrimary;
    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
    assert_eq!(layout.mode, ClaudeHomeMode::Direct);
    assert!(layout.overlay_dir.is_none());
    assert_eq!(layout.process_home(), temp.path().join(".claude").as_path());
}

#[test]
fn the_isolated_data_layout_is_refused_for_claude() {
    let temp = tempdir().expect("temp");
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude-work").expect("instance"),
        DriverKind::Claude,
    );
    config.storage_layout = StorageLayout::IsolatedData;
    let error = resolve_claude_home(&config, temp.path()).expect_err("must be refused");
    assert!(
        matches!(error, ClaudeHomeError::IsolatedDataUnsupported { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn overlay_projects_shared_entries_and_isolates_the_credential() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let overlay = temp.path().join("overlay");
    fs::create_dir_all(native.join("projects")).expect("native projects");
    fs::create_dir_all(&overlay).expect("overlay");
    fs::write(native.join("settings.json"), "{}").expect("native settings");
    fs::write(native.join(".credentials.json"), "native-token").expect("native credentials");
    fs::write(overlay.join(".credentials.json"), "overlay-token").expect("overlay credentials");

    let layout = resolve_claude_home(
        &overlay_config(&native, &overlay, "claude-work"),
        temp.path(),
    )
    .expect("layout");
    assert_eq!(layout.mode, ClaudeHomeMode::AuthOverlay);
    assert_eq!(layout.process_home(), overlay.as_path());
    materialize_claude_overlay(&layout).expect("materialize");

    // Shared entries are single-level direct symlinks back to the native home.
    for entry in ["projects", "skills", "settings.json"] {
        assert!(
            fs::symlink_metadata(overlay.join(entry))
                .expect("link")
                .file_type()
                .is_symlink(),
            "{entry} must be a symlink"
        );
    }
    // The credential stays a real, private file inside the overlay.
    assert!(!fs::symlink_metadata(overlay.join(".credentials.json"))
        .expect("credential")
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_to_string(overlay.join(".credentials.json")).expect("credential"),
        "overlay-token"
    );
}

#[test]
fn a_copied_overlay_directory_is_a_structured_conflict() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let overlay = temp.path().join("overlay");
    fs::create_dir_all(native.join("projects")).expect("native projects");
    // A previous run (or the user) copied the native home into the overlay.
    fs::create_dir_all(overlay.join("projects")).expect("copied projects");

    let layout = resolve_claude_home(
        &overlay_config(&native, &overlay, "claude-work"),
        temp.path(),
    )
    .expect("layout");
    let error = materialize_claude_overlay(&layout).expect_err("a copied home must be refused");
    assert!(
        matches!(error, ClaudeHomeError::EntryConflict { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn a_symlinked_credential_is_refused() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let overlay = temp.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::create_dir_all(&overlay).expect("overlay");
    fs::write(native.join(".credentials.json"), "native-token").expect("native credentials");
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        native.join(".credentials.json"),
        overlay.join(".credentials.json"),
    )
    .expect("plant link");

    let layout = resolve_claude_home(
        &overlay_config(&native, &overlay, "claude-work"),
        temp.path(),
    )
    .expect("layout");
    let error = materialize_claude_overlay(&layout).expect_err("a linked credential is refused");
    assert!(
        matches!(error, ClaudeHomeError::PrivateEntrySymlink { .. }),
        "unexpected error: {error:?}"
    );
}

#[cfg(unix)]
#[test]
fn the_overlay_is_private_and_the_native_home_is_left_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let overlay = temp.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::set_permissions(&native, fs::Permissions::from_mode(0o755)).expect("native mode");

    let layout = resolve_claude_home(
        &overlay_config(&native, &overlay, "claude-work"),
        temp.path(),
    )
    .expect("layout");
    materialize_claude_overlay(&layout).expect("materialize");

    let overlay_mode = fs::metadata(&overlay)
        .expect("overlay")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(overlay_mode, 0o700, "the managed overlay must be private");
    let native_mode = fs::metadata(&native).expect("native").permissions().mode() & 0o777;
    assert_eq!(
        native_mode, 0o755,
        "the vendor's own home must not be chmod-ed by us"
    );
}

#[cfg(unix)]
#[test]
fn an_overlay_replaced_by_a_link_is_refused() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let elsewhere = temp.path().join("elsewhere");
    let overlay = temp.path().join("overlay");
    fs::create_dir_all(&native).expect("native");
    fs::create_dir_all(&elsewhere).expect("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, &overlay).expect("plant link");

    let layout = resolve_claude_home(
        &overlay_config(&native, &overlay, "claude-work"),
        temp.path(),
    )
    .expect("layout");
    let error = materialize_claude_overlay(&layout).expect_err("a linked overlay is refused");
    assert!(
        matches!(error, ClaudeHomeError::ManagedDirectoryNotPrivate { .. }),
        "unexpected error: {error:?}"
    );
}

#[test]
fn the_child_environment_never_rewrites_home_or_xdg() {
    let temp = tempdir().expect("temp");
    let native = temp.path().join("native");
    let overlay = temp.path().join("overlay");
    let config = overlay_config(&native, &overlay, "claude-work");
    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
    let env = claude_environment(
        &config,
        &layout,
        &HashMap::from([
            ("HOME".to_string(), "/Users/example".to_string()),
            (
                "XDG_CONFIG_HOME".to_string(),
                "/Users/example/.config".to_string(),
            ),
            (
                "XDG_DATA_HOME".to_string(),
                "/Users/example/.local/share".to_string(),
            ),
        ]),
    );
    assert_eq!(env.get("HOME").map(String::as_str), Some("/Users/example"));
    assert_eq!(
        env.get("XDG_CONFIG_HOME").map(String::as_str),
        Some("/Users/example/.config")
    );
    assert_eq!(
        env.get("XDG_DATA_HOME").map(String::as_str),
        Some("/Users/example/.local/share")
    );
    assert_eq!(
        env.get("CLAUDE_CONFIG_DIR").map(String::as_str),
        Some(overlay.to_string_lossy().as_ref())
    );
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

    let layout = resolve_claude_home(&config, temp.path()).expect("layout");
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
