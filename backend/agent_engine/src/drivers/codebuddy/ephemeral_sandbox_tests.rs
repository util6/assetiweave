use std::fs;

use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId, StorageLayout};

use super::*;
use crate::drivers::codebuddy::home::resolve_codebuddy_home_layout;

#[test]
fn sandbox_symlinks_instance_credentials_isolates_projects_and_cleans_up_on_drop() {
    let temp = tempfile::tempdir().expect("tempdir");
    let host_home = temp.path().join("host");
    let native_cb = host_home.join(".codebuddy");
    fs::create_dir_all(native_cb.join("projects")).expect("native projects");
    fs::write(
        native_cb.join("auth.json"),
        b"{\"access_token\":\"native\"}",
    )
    .expect("native auth");

    let mut cfg = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("cb-work").expect("instance"),
        DriverKind::CodeBuddy,
    );
    cfg.storage_layout = StorageLayout::AuthOverlay;
    let layout = resolve_codebuddy_home_layout(&cfg, &host_home);
    fs::create_dir_all(layout.overlay_dir.join("projects")).expect("overlay projects");
    fs::write(
        layout.overlay_dir.join(".credentials.json"),
        b"{\"token\":\"overlay\"}",
    )
    .expect("overlay cred");

    let sandbox_root = {
        let sandbox = DisposableCodeBuddySandbox::prepare_in(&temp.path().join("base"), &layout)
            .expect("prepare sandbox");
        let root = sandbox.path().to_path_buf();
        assert!(!fs::symlink_metadata(root.join("projects"))
            .expect("local projects")
            .file_type()
            .is_symlink());
        assert!(
            !root.join("auth.json").exists(),
            "overlay account must never borrow native auth.json"
        );
        assert!(fs::symlink_metadata(root.join(".credentials.json"))
            .expect("overlay cred symlink")
            .file_type()
            .is_symlink());
        fs::write(root.join("projects/tmp.jsonl"), b"{}").expect("write tmp session");
        assert!(!native_cb.join("projects/tmp.jsonl").exists());
        assert!(!layout.overlay_dir.join("projects/tmp.jsonl").exists());
        root
    };

    assert!(!sandbox_root.exists());
}

#[test]
fn disposable_policy_overrides_config_dir_while_keeping_region_switch() {
    let temp = tempfile::tempdir().expect("tempdir");
    let policy = DisposableCodeBuddyEnvironmentPolicy {
        host_home: temp.path().join("host"),
        sandbox_dir: temp.path().join("sandbox"),
    };
    let mut cfg = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("cb-cn").expect("instance"),
        DriverKind::CodeBuddy,
    );
    cfg.region = Some("china".to_string());
    let mut env = BTreeMap::new();
    policy.apply(&mut env, &cfg);
    assert_eq!(
        env.get(CONFIG_DIR_VAR).map(String::as_str),
        Some(temp.path().join("sandbox").to_string_lossy().as_ref())
    );
    assert_eq!(
        env.get("CODEBUDDY_INTERNET_ENVIRONMENT")
            .map(String::as_str),
        Some("internal")
    );
}
