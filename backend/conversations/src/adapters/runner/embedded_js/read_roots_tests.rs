use super::*;
use serde_json::json;
use uuid::Uuid;

#[test]
fn validate_declared_read_root_enforces_home_prefix_and_denylist() {
    assert!(validate_declared_read_root("~/.workbuddy").is_ok());
    assert!(validate_declared_read_root("~/.gemini/antigravity-ide").is_ok());
    assert!(validate_declared_read_root("~/Library/Application Support/AionUi").is_ok());

    assert!(validate_declared_read_root("~").is_err());
    assert!(validate_declared_read_root("~/").is_err());
    assert!(validate_declared_read_root("/etc/passwd").is_err());
    assert!(validate_declared_read_root("relative/path").is_err());
    assert!(validate_declared_read_root("~/.codex/../.ssh").is_err());
    assert!(validate_declared_read_root("~/.ssh").is_err());
    assert!(validate_declared_read_root("~/.ssh/id_rsa").is_err());
    assert!(validate_declared_read_root("~/.aws/credentials").is_err());
    assert!(validate_declared_read_root("~/.config/gh").is_err());
    assert!(validate_declared_read_root("~/.config").is_err());
    assert!(validate_declared_read_root("~/Library/Keychains").is_err());
}

#[test]
fn resolve_allowed_read_roots_discovers_provider_instances_from_settings_json() {
    let root = std::env::temp_dir().join(format!("aiw-read-roots-{}", Uuid::new_v4()));
    let driver_dir = root.join("driver");
    let shell_dir = root.join("shell-userdata");
    let instance_home = root.join("custom-codex-home");
    let extra_env_home = root.join("custom-opencode-data");
    fs::create_dir_all(&driver_dir).unwrap();
    fs::create_dir_all(&shell_dir).unwrap();
    fs::create_dir_all(&instance_home).unwrap();
    fs::create_dir_all(&extra_env_home).unwrap();

    fs::write(
        shell_dir.join("settings.json"),
        json!({
            "providerInstances": {
                "codex_alt": {
                    "driver": "codex",
                    "enabled": true,
                    "config": { "homePath": instance_home }
                },
                "disabled_one": {
                    "driver": "codex",
                    "enabled": false,
                    "config": { "homePath": "/tmp/should-not-appear-aiw" }
                },
                "opencode_alt": {
                    "driver": "opencode",
                    "enabled": true,
                    "environment": [
                        { "name": "OPENCODE_DATA_DIR", "value": extra_env_home }
                    ]
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let source = json!({
        "location": shell_dir,
        "config": {}
    });
    let resolved = resolve_allowed_read_roots(&driver_dir, None, &[], &source, &[]);
    let canon_instance = fs::canonicalize(&instance_home).unwrap();
    let canon_env = fs::canonicalize(&extra_env_home).unwrap();
    assert!(
        resolved.contains(&canon_instance),
        "missing {canon_instance:?} in {resolved:?}"
    );
    assert!(
        resolved.contains(&canon_env),
        "missing {canon_env:?} in {resolved:?}"
    );
    assert!(!resolved
        .iter()
        .any(|p| p.to_string_lossy().contains("should-not-appear-aiw")));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolve_root_allow_missing_preserves_optional_nonexistent_child() {
    let root = std::env::temp_dir().join(format!("aiw-missing-root-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let missing = root.join("nonexistent-subdir");
    let resolved = resolve_root_allow_missing(&missing).expect("should resolve missing root");
    assert_eq!(
        resolved,
        fs::canonicalize(&root).unwrap().join("nonexistent-subdir")
    );
    let _ = fs::remove_dir_all(&root);
}
