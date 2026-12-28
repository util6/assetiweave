use super::*;

#[test]
fn read_only_load_returns_none_without_creating_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let loaded = load_cli_policy_key(dir.path()).expect("load missing");
    assert!(loaded.is_none());
    assert!(!cli_policy_key_path(dir.path()).exists());
    assert!(!dir.path().join(".runtime").exists());
}

#[test]
fn load_or_create_generates_persistent_32_byte_key_with_strict_unix_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let first = load_or_create_cli_policy_key(dir.path()).expect("create key");
    let second = load_or_create_cli_policy_key(dir.path()).expect("reload key");
    let read_only = load_cli_policy_key(dir.path())
        .expect("read only reload")
        .expect("key exists");
    assert_eq!(first, second);
    assert_eq!(first, read_only);
    assert_ne!(first, [0u8; 32]);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(cli_policy_key_path(dir.path()))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn read_only_load_rejects_corrupt_length() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = cli_policy_key_path(dir.path());
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, b"too-short").expect("write");
    assert!(load_cli_policy_key(dir.path()).is_err());
}
