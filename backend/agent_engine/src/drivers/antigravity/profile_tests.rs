use std::{fs, os::unix::fs::PermissionsExt as _};

use agent_contracts::{ProviderInstanceId, StorageLayout};

use super::{
    super::{config::AntigravityAuthMethod, storage::resolve_instance_directories},
    *,
};

fn directories(root: &std::path::Path) -> AntigravityInstanceDirectories {
    resolve_instance_directories(
        root,
        &root.join("accounts"),
        &root.join("native"),
        &ProviderInstanceId::parse("google-personal").expect("id"),
        StorageLayout::AuthOverlay,
    )
    .expect("directories")
}

#[test]
fn prepare_profile_creates_private_directories_and_settings() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    let auth = AntigravityAuthConfig::personal();
    let profile = prepare_profile(&dirs, &auth, AntigravityPlatform::MacOs).expect("profile");

    assert!(profile.gemini_home.is_dir());
    assert!(profile.acp_directory.is_dir());
    assert!(profile.temp_directory.is_dir());
    assert!(profile.gemini_home.starts_with(root.path()));
    assert!(profile.temp_directory.starts_with(root.path()));

    #[cfg(unix)]
    assert_eq!(
        fs::metadata(&profile.gemini_home)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    #[cfg(unix)]
    assert_eq!(
        fs::metadata(&profile.settings_path)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o600
    );

    let settings: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&profile.settings_path).expect("settings"))
            .expect("json");
    assert_eq!(settings["auth"]["type"], "oauth-personal");
    assert!(!fs::read_to_string(&profile.settings_path)
        .expect("settings")
        .contains("api_key"));
}

#[test]
fn prepare_profile_replaces_previous_settings_atomically() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::Linux,
    )
    .expect("first");
    let auth = AntigravityAuthConfig {
        auth_method: AntigravityAuthMethod::OAuthBusiness,
        gcp_project: "project".to_string(),
        gcp_location: "global".to_string(),
        ..AntigravityAuthConfig::default()
    };
    let profile = prepare_profile(&dirs, &auth, AntigravityPlatform::Linux).expect("second");
    let rendered = fs::read_to_string(&profile.settings_path).expect("settings");
    assert!(rendered.contains("oauth-business"));
    assert!(rendered.contains("\"project\":\"project\""));
}

#[test]
fn prepare_profile_refuses_a_linked_profile_directory() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    let outside = root.path().join("outside");
    fs::create_dir_all(&outside).expect("outside");
    fs::create_dir_all(dirs.profile.parent().expect("parent")).expect("parent");
    std::os::unix::fs::symlink(&outside, &dirs.profile).expect("symlink");

    let error = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect_err("linked profile is rejected");
    assert!(format!("{error}").contains("not a real directory"));
}

#[test]
fn prepare_profile_refuses_a_linked_settings_file() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    let profile = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile");
    let outside = root.path().join("outside.json");
    fs::write(&outside, "{}").expect("outside");
    fs::remove_file(&profile.settings_path).expect("remove");
    std::os::unix::fs::symlink(&outside, &profile.settings_path).expect("symlink");

    let error = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect_err("linked settings rejected");
    // The overlay refuses a symlinked private entry before the settings writer is reached.
    assert!(
        format!("{error}").contains("must be a real file, not a symlink"),
        "unexpected error: {error}"
    );
}

#[test]
fn removing_saved_sign_in_spares_conversations_and_projects() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    let profile = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile");
    fs::write(&profile.token_path, "{\"refresh_token\":\"secret\"}").expect("token");
    fs::write(&profile.cli_token_path, "{\"token\":{}}").expect("cli token");
    let conversations = profile.acp_directory.join("conversations");
    fs::create_dir_all(&conversations).expect("conversations");
    let conversation = conversations.join("thread.db");
    fs::write(&conversation, "history").expect("conversation");
    let project = profile.gemini_home.join("project");
    fs::write(&project, "work").expect("project");

    assert!(has_saved_sign_in(&profile));
    let removed = remove_saved_sign_in(&profile).expect("sign out");
    assert_eq!(removed.len(), 2);
    assert!(!profile.token_path.exists());
    assert!(!profile.cli_token_path.exists());
    assert!(conversation.exists());
    assert!(project.exists());
    assert!(!has_saved_sign_in(&profile));
}

#[test]
fn removing_saved_sign_in_refuses_a_linked_token_file() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    let profile = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile");
    let outside = root.path().join("outside-token");
    fs::write(&outside, "secret").expect("outside");
    std::os::unix::fs::symlink(&outside, &profile.token_path).expect("symlink");

    let error = remove_saved_sign_in(&profile).expect_err("linked token rejected");
    assert!(format!("{error}").contains("refusing to delete"));
    assert!(outside.exists());
}

#[test]
fn prepare_profile_mirrors_cli_token_to_jetski_standalone_token() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    fs::create_dir_all(dirs.acp_directory()).expect("acp dir");
    fs::write(
        dirs.cli_token_path(),
        r#"{"token":{"access_token":"tok","refresh_token":"ref","expiry":"2099-01-01T00:00:00Z"}}"#,
    )
    .expect("cli token");

    let profile = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile");
    let cli_parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&profile.cli_token_path).expect("read cli token"))
            .expect("json");
    assert_eq!(cli_parsed["auth_method"], "consumer");
    assert_eq!(cli_parsed["token"]["token_type"], "Bearer");
    assert_eq!(cli_parsed["token"]["access_token"], "tok");

    let standalone = profile.gemini_home.join("jetski-standalone-oauth-token");
    assert!(standalone.is_file());
    let parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&standalone).expect("read standalone")).expect("json");
    assert_eq!(parsed["auth_method"], "consumer");
    assert_eq!(parsed["token"]["token_type"], "Bearer");
    assert_eq!(parsed["token"]["access_token"], "tok");
    assert!(has_saved_sign_in(&profile));
}

#[test]
fn prepare_profile_heals_legacy_oauth_personal_in_both_cli_token_files() {
    let root = tempfile::tempdir().expect("tempdir");
    let dirs = directories(root.path());
    fs::create_dir_all(dirs.acp_directory()).expect("acp dir");
    fs::write(
        dirs.cli_token_path(),
        r#"{"token":{"access_token":"tok","refresh_token":"ref","expiry":"2099-01-01T00:00:00Z"},"id_token_email":"dev@example.com"}"#,
    )
    .expect("legacy cli token");
    let standalone = dirs.profile.join("jetski-standalone-oauth-token");
    fs::write(
        &standalone,
        r#"{"auth_method":"oauth-personal","token":{"access_token":"tok","refresh_token":"ref","token_type":"Bearer","expiry":"2099-01-01T00:00:00Z"}}"#,
    )
    .expect("stale standalone token");

    let profile = prepare_profile(
        &dirs,
        &AntigravityAuthConfig::personal(),
        AntigravityPlatform::MacOs,
    )
    .expect("profile");

    let cli_parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&profile.cli_token_path).expect("read cli token"))
            .expect("json");
    assert_eq!(cli_parsed["auth_method"], "consumer");
    assert_eq!(cli_parsed["token"]["token_type"], "Bearer");
    assert_eq!(cli_parsed["id_token_email"], "dev@example.com");

    let standalone_parsed: serde_json::Value =
        serde_json::from_slice(&fs::read(&standalone).expect("read standalone")).expect("json");
    assert_eq!(standalone_parsed["auth_method"], "consumer");
    assert_eq!(standalone_parsed["token"]["token_type"], "Bearer");
    assert_eq!(standalone_parsed["id_token_email"], "dev@example.com");
}
