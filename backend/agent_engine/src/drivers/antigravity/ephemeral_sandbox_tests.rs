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
