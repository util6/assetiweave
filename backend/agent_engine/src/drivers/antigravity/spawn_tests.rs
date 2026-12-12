use std::{collections::BTreeMap, fs};

use agent_contracts::{ProviderEnvVar, ProviderInstanceId, StorageLayout};

use super::{
    super::{
        config::AntigravityAuthMethod, profile::prepare_profile,
        storage::resolve_instance_directories,
    },
    *,
};

fn profile_for(root: &std::path::Path, instance: &str) -> AntigravityProfile {
    let directories = resolve_instance_directories(
        root,
        &root.join("accounts"),
        &root.join("native"),
        &ProviderInstanceId::parse(instance).expect("id"),
        StorageLayout::AuthOverlay,
    )
    .expect("directories");
    prepare_profile(
        &directories,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile")
}

fn base_environment() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("PATH".to_string(), "/usr/local/bin:/usr/bin".to_string()),
        ("HOME".to_string(), "/Users/example".to_string()),
        ("GEMINI_API_KEY".to_string(), "host-key".to_string()),
        (
            "GOOGLE_APPLICATION_CREDENTIALS".to_string(),
            "/secret/service-account.json".to_string(),
        ),
        (
            "GEMINI_HOME".to_string(),
            "/Users/example/.gemini".to_string(),
        ),
        ("BROWSER".to_string(), "open -a Safari".to_string()),
        ("AGY_ACP_FORCE_FILE_STORAGE".to_string(), "0".to_string()),
        ("UNRELATED".to_string(), "keep".to_string()),
    ])
}

fn launch_plan(profile: &AntigravityProfile) -> AntigravityLaunchPlan {
    build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy/bin/antigravity"),
        profile,
        cwd: std::path::Path::new("/workspace"),
        base_env: &base_environment(),
        auth: &AntigravityAuthConfig::personal(),
        platform: AntigravityPlatform::MacOs,
        runtime_temp_directory: None,
        extra_args: &["--debug".to_string()],
        env_overrides: &[],
        native_profile: false,
    })
    .expect("launch plan")
}

#[test]
fn host_credentials_and_runtime_overrides_are_stripped() {
    let stripped = strip_host_environment(&base_environment());
    for key in [
        "GEMINI_API_KEY",
        "GOOGLE_APPLICATION_CREDENTIALS",
        "GEMINI_HOME",
        "BROWSER",
        "AGY_ACP_FORCE_FILE_STORAGE",
    ] {
        assert!(!stripped.contains_key(key), "{key} must be stripped");
    }
    assert_eq!(stripped.get("UNRELATED"), Some(&"keep".to_string()));
    assert_eq!(
        stripped.get("PATH"),
        Some(&"/usr/local/bin:/usr/bin".to_string())
    );
}

#[test]
fn personal_oauth_gets_an_isolated_private_profile_environment() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "google-personal");
    let plan = launch_plan(&profile);

    assert_eq!(
        plan.env.get("GEMINI_HOME"),
        Some(&profile.gemini_home.to_string_lossy().to_string())
    );
    assert_eq!(
        plan.env.get("AGY_ACP_FORCE_FILE_STORAGE"),
        Some(&"1".to_string())
    );
    assert_eq!(
        plan.env.get("AGY_CLI_FORCE_FILE_TOKEN_STORAGE"),
        Some(&"1".to_string())
    );
    assert_eq!(
        plan.env.get("AGY_CLI_DISABLE_AUTO_UPDATE"),
        Some(&"true".to_string())
    );
    assert_eq!(plan.env.get("PYTHONUNBUFFERED"), Some(&"1".to_string()));
    assert_eq!(plan.env.get("ELECTRON_RUN_AS_NODE"), Some(&"1".to_string()));
    assert_eq!(plan.env.get("BROWSER"), Some(&"/usr/bin/true".to_string()));
    assert_eq!(
        plan.env.get("SSH_CONNECTION"),
        Some(&"127.0.0.1 0 127.0.0.1 0".to_string())
    );
    assert_eq!(
        plan.env.get("TMPDIR"),
        Some(&profile.temp_directory.to_string_lossy().to_string())
    );
    assert!(!plan.env.contains_key("GEMINI_API_KEY"));
    assert!(!plan.env.contains_key("GOOGLE_APPLICATION_CREDENTIALS"));
}

#[test]
fn launch_arguments_point_at_the_isolated_gemini_home() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "google-work");
    let plan = launch_plan(&profile);
    assert_eq!(
        plan.args,
        vec![
            "acp",
            "--gemini-dir",
            profile.gemini_home.to_str().expect("utf-8 path"),
            "--app-data-dir",
            "antigravity-acp",
            "--debug",
        ]
    );
    assert_eq!(plan.resume_mode, AntigravityResumeMode::Resume);
    assert_eq!(plan.cwd, std::path::Path::new("/workspace"));
}

#[test]
fn api_key_methods_inject_only_their_own_credential() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "api-key");
    let auth = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::AgentPlatform,
        api_key: "configured-key".to_string(),
        ..AntigravityAuthConfig::default()
    };
    let plan = build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy"),
        profile: &profile,
        cwd: root.path(),
        base_env: &base_environment(),
        auth: &auth,
        platform: AntigravityPlatform::MacOs,
        runtime_temp_directory: None,
        extra_args: &[],
        env_overrides: &[],
        native_profile: false,
    })
    .expect("launch plan");
    assert_eq!(
        plan.env.get("GOOGLE_API_KEY"),
        Some(&"configured-key".to_string())
    );
    assert!(!plan.env.contains_key("GEMINI_API_KEY"));
    assert!(!plan.env.contains_key("SSH_CONNECTION"));
    assert!(!plan.env.contains_key("AGY_CLI_FORCE_FILE_TOKEN_STORAGE"));
}

#[test]
fn incomplete_auth_configuration_blocks_spawning() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "missing-key");
    let auth = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::GeminiApiKey,
        ..AntigravityAuthConfig::default()
    };
    let error = build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy"),
        profile: &profile,
        cwd: root.path(),
        base_env: &base_environment(),
        auth: &auth,
        platform: AntigravityPlatform::MacOs,
        runtime_temp_directory: None,
        extra_args: &[],
        env_overrides: &[],
        native_profile: false,
    })
    .expect_err("missing key rejected");
    assert!(matches!(error, ProviderError::Validation { .. }));
}

#[test]
fn two_instances_never_share_environment_or_directories() {
    let root = tempfile::tempdir().expect("tempdir");
    let first = profile_for(root.path(), "account-one");
    let second = profile_for(root.path(), "account-two");
    let first_plan = launch_plan(&first);
    let second_plan = launch_plan(&second);
    assert_ne!(
        first_plan.env["GEMINI_HOME"],
        second_plan.env["GEMINI_HOME"]
    );
    assert_ne!(first_plan.args[2], second_plan.args[2]);
    assert_ne!(first_plan.env["TMPDIR"], second_plan.env["TMPDIR"]);
}

#[test]
fn runtime_temp_override_replaces_the_profile_temp() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "temp-override");
    let runtime_temp = root.path().join("run-temp");
    fs::create_dir_all(&runtime_temp).expect("temp");
    let plan = build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy"),
        profile: &profile,
        cwd: root.path(),
        base_env: &base_environment(),
        auth: &AntigravityAuthConfig::personal(),
        platform: AntigravityPlatform::MacOs,
        runtime_temp_directory: Some(&runtime_temp),
        extra_args: &[],
        env_overrides: &[],
        native_profile: false,
    })
    .expect("launch plan");
    assert_eq!(
        plan.env.get("TMPDIR"),
        Some(&runtime_temp.to_string_lossy().to_string())
    );
}

#[test]
fn linux_ca_bundle_is_injected_only_when_the_host_has_none() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "linux-ca");
    let bundle = root.path().join("ca-bundle.crt");
    fs::write(&bundle, "cert").expect("bundle");
    let mut base = base_environment();
    base.insert(
        "NIX_SSL_CERT_FILE".to_string(),
        bundle.to_string_lossy().to_string(),
    );
    let plan = build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy"),
        profile: &profile,
        cwd: root.path(),
        base_env: &base,
        auth: &AntigravityAuthConfig::personal(),
        platform: AntigravityPlatform::Linux,
        runtime_temp_directory: None,
        extra_args: &[],
        env_overrides: &[],
        native_profile: false,
    })
    .expect("launch plan");
    assert_eq!(
        plan.env.get("SSL_CERT_FILE"),
        Some(&bundle.to_string_lossy().to_string())
    );

    base.insert("SSL_CERT_FILE".to_string(), "/existing.pem".to_string());
    let plan = build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy"),
        profile: &profile,
        cwd: root.path(),
        base_env: &base,
        auth: &AntigravityAuthConfig::personal(),
        platform: AntigravityPlatform::Linux,
        runtime_temp_directory: None,
        extra_args: &[],
        env_overrides: &[],
        native_profile: false,
    })
    .expect("launch plan");
    assert_eq!(
        plan.env.get("SSL_CERT_FILE"),
        Some(&"/existing.pem".to_string())
    );
}

#[test]
fn windows_temp_aliases_are_both_set() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "windows-temp");
    let environment = build_instance_environment(
        &profile,
        &base_environment(),
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::Windows,
        None,
        &[],
        false,
    );
    let expected = profile.temp_directory.to_string_lossy().to_string();
    assert_eq!(environment.get("TEMP"), Some(&expected));
    assert_eq!(environment.get("TMP"), Some(&expected));
    assert!(!environment.contains_key("TMPDIR"));
}

#[test]
fn native_and_isolated_plans_apply_gcp_config_and_env_overrides() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "gcp-env");
    let auth = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::OAuthBusiness,
        gcp_project: "my-gcp-project".to_string(),
        gcp_location: "us-central1".to_string(),
        ..AntigravityAuthConfig::default()
    };
    let overrides = vec![
        ProviderEnvVar {
            name: "CUSTOM_GATEWAY".to_string(),
            value: "https://gateway.internal".to_string(),
            sensitive: false,
            secret_ref: None,
        },
        ProviderEnvVar {
            name: "EMPTY_SECRET".to_string(),
            value: String::new(),
            sensitive: true,
            secret_ref: Some("ref".to_string()),
        },
    ];
    for native_profile in [true, false] {
        let plan = build_launch_plan(AntigravityLaunchInput {
            executable: std::path::Path::new("/opt/agy"),
            profile: &profile,
            cwd: root.path(),
            base_env: &base_environment(),
            auth: &auth,
            platform: AntigravityPlatform::MacOs,
            runtime_temp_directory: None,
            extra_args: &[],
            env_overrides: &overrides,
            native_profile,
        })
        .expect("launch plan");
        assert_eq!(
            plan.env.get("GOOGLE_CLOUD_PROJECT").map(String::as_str),
            Some("my-gcp-project")
        );
        assert_eq!(
            plan.env.get("GOOGLE_CLOUD_LOCATION").map(String::as_str),
            Some("us-central1")
        );
        assert_eq!(
            plan.env.get("CUSTOM_GATEWAY").map(String::as_str),
            Some("https://gateway.internal")
        );
        assert!(!plan.env.contains_key("EMPTY_SECRET"));
    }
}

#[test]
fn native_profile_strips_parent_harness_recursion_and_forced_file_storage() {
    let root = tempfile::tempdir().expect("tempdir");
    let profile = profile_for(root.path(), "native-harness-strip");
    let mut base = base_environment();
    base.insert("AGY_ACP_FORCE_FILE_STORAGE".to_string(), "1".to_string());
    base.insert(
        "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
        "1".to_string(),
    );
    base.insert(
        "ANTIGRAVITY_APP_DATA_DIR".to_string(),
        "/tmp/parent/antigravity-acp".to_string(),
    );
    base.insert(
        "ANTIGRAVITY_LS_ADDRESS".to_string(),
        "localhost:51683".to_string(),
    );
    base.insert("ELECTRON_RUN_AS_NODE".to_string(), "1".to_string());
    base.insert(
        "HTTP_PROXY".to_string(),
        "http://127.0.0.1:7890".to_string(),
    );

    let plan = build_launch_plan(AntigravityLaunchInput {
        executable: std::path::Path::new("/opt/agy"),
        profile: &profile,
        cwd: root.path(),
        base_env: &base,
        auth: &AntigravityAuthConfig::personal(),
        platform: AntigravityPlatform::MacOs,
        runtime_temp_directory: None,
        extra_args: &[],
        env_overrides: &[],
        native_profile: true,
    })
    .expect("launch plan");

    for stripped in [
        "AGY_ACP_FORCE_FILE_STORAGE",
        "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
        "ANTIGRAVITY_APP_DATA_DIR",
        "ANTIGRAVITY_LS_ADDRESS",
        "ELECTRON_RUN_AS_NODE",
        "BROWSER",
    ] {
        assert!(!plan.env.contains_key(stripped), "{stripped} leaked");
    }
    assert_eq!(
        plan.env.get("HTTP_PROXY").map(String::as_str),
        Some("http://127.0.0.1:7890")
    );
    assert_eq!(
        plan.env.get("GEMINI_API_KEY").map(String::as_str),
        Some("host-key")
    );
}
