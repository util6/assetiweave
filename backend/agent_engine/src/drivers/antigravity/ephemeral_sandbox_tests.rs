use std::fs;

use super::*;
use crate::drivers::antigravity::config::AntigravityAuthConfig;

fn fake_profile(root: &std::path::Path) -> AntigravityProfile {
    let acp_dir = root.join("antigravity-acp");
    fs::create_dir_all(&acp_dir).expect("create acp dir");
    fs::create_dir_all(root.join("brain")).expect("create native brain");
    fs::create_dir_all(acp_dir.join("conversations")).expect("create native acp conversations");
    fs::write(root.join("oauth_creds.json"), b"{}").expect("write oauth");
    fs::write(acp_dir.join("acp_token.json"), b"{}").expect("write acp token");
    AntigravityProfile {
        gemini_home: root.to_path_buf(),
        acp_directory: acp_dir.clone(),
        token_path: acp_dir.join("acp_token.json"),
        cli_token_path: acp_dir.join("antigravity-oauth-token"),
        temp_directory: root.join("tmp"),
        settings_path: acp_dir.join("settings.json"),
    }
}

#[test]
fn sandbox_symlinks_only_credentials_isolates_sessions_and_cleans_up_on_drop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let real_profile = fake_profile(&temp.path().join("real"));
    let auth = AntigravityAuthConfig::default();

    let sandbox_root = {
        let sandbox = DisposableAntigravitySandbox::prepare_in(
            &temp.path().join("base"),
            &real_profile,
            &auth,
            false,
        )
        .expect("prepare sandbox");
        let root = sandbox.root().to_path_buf();
        assert!(root.exists());
        assert!(fs::symlink_metadata(root.join("oauth_creds.json"))
            .expect("oauth symlink")
            .file_type()
            .is_symlink());
        assert!(
            fs::symlink_metadata(root.join("antigravity-acp/acp_token.json"))
                .expect("acp token symlink")
                .file_type()
                .is_symlink()
        );
        assert!(!fs::symlink_metadata(root.join("brain"))
            .expect("local brain")
            .file_type()
            .is_symlink());
        assert!(
            !fs::symlink_metadata(root.join("antigravity-acp/conversations"))
                .expect("local acp conversations")
                .file_type()
                .is_symlink()
        );
        assert!(!root.join("google_accounts.json").exists());
        assert!(root.join("antigravity-acp/settings.json").is_file());

        fs::write(root.join("antigravity-acp/conversations/probe.db"), b"tmp")
            .expect("write probe db");
        assert!(!real_profile
            .acp_directory
            .join("conversations/probe.db")
            .exists());
        root
    };

    assert!(
        !sandbox_root.exists(),
        "dropping the sandbox must delete all captured session files"
    );
}

#[test]
fn sandbox_syncs_refreshed_cli_token_back_to_overlay_on_drop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let real_profile = fake_profile(&temp.path().join("real"));
    let old_token = r#"{"auth_method":"consumer","token":{"access_token":"old","refresh_token":"ref","token_type":"Bearer","expiry":"2026-01-01T00:00:00Z"}}"#;
    let new_token = r#"{"auth_method":"consumer","token":{"access_token":"new","refresh_token":"ref-2","token_type":"Bearer","expiry":"2099-01-01T00:00:00Z"}}"#;
    fs::write(&real_profile.cli_token_path, old_token).expect("write old cli token");
    let standalone_target = real_profile
        .gemini_home
        .join("jetski-standalone-oauth-token");
    fs::write(&standalone_target, old_token).expect("write old standalone token");
    let auth = AntigravityAuthConfig::default();

    {
        let sandbox = DisposableAntigravitySandbox::prepare_in(
            &temp.path().join("base"),
            &real_profile,
            &auth,
            true,
        )
        .expect("prepare sandbox");
        let sandbox_cli = sandbox
            .root()
            .join("antigravity-acp/antigravity-oauth-token");
        assert!(fs::symlink_metadata(&sandbox_cli)
            .expect("meta")
            .file_type()
            .is_symlink());
        // Simulate `agy` atomically replacing the symlink with a fresh real file.
        fs::remove_file(&sandbox_cli).expect("unlink");
        fs::write(&sandbox_cli, new_token).expect("write refreshed token");
    }

    assert_eq!(
        fs::read_to_string(&real_profile.cli_token_path).expect("read cli"),
        new_token
    );
    assert_eq!(
        fs::read_to_string(&standalone_target).expect("read standalone"),
        new_token
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            fs::metadata(&real_profile.cli_token_path)
                .expect("cli meta")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&standalone_target)
                .expect("standalone meta")
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn sandbox_never_writes_back_for_native_primary() {
    let temp = tempfile::tempdir().expect("tempdir");
    let real_profile = fake_profile(&temp.path().join("real"));
    let old_token = r#"{"auth_method":"consumer","token":{"access_token":"old","refresh_token":"ref","token_type":"Bearer"}}"#;
    let new_token = r#"{"auth_method":"consumer","token":{"access_token":"new","refresh_token":"ref-2","token_type":"Bearer"}}"#;
    fs::write(&real_profile.cli_token_path, old_token).expect("write old cli token");
    let auth = AntigravityAuthConfig::default();

    {
        let sandbox = DisposableAntigravitySandbox::prepare_in(
            &temp.path().join("base"),
            &real_profile,
            &auth,
            false,
        )
        .expect("prepare sandbox");
        let sandbox_cli = sandbox
            .root()
            .join("antigravity-acp/antigravity-oauth-token");
        fs::remove_file(&sandbox_cli).expect("unlink");
        fs::write(&sandbox_cli, new_token).expect("write refreshed token");
    }

    assert_eq!(
        fs::read_to_string(&real_profile.cli_token_path).expect("read cli"),
        old_token
    );
}
