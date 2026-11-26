use agent_contracts::ProviderInstanceId;

use super::*;

fn instance_id(raw: &str) -> ProviderInstanceId {
    ProviderInstanceId::parse(raw).expect("valid id")
}

#[test]
fn writes_and_reads_credentials_with_restricted_permissions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = ProviderCredentialStore::new(dir.path().join("credentials"));
    let id = instance_id("codex-work");

    let reference = store.write(&id, b"{\"token\":\"secret\"}").expect("write");
    assert_eq!(reference, "codex-work");
    assert_eq!(
        store.read(&id).expect("read"),
        Some(b"{\"token\":\"secret\"}".to_vec())
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file_mode = std::fs::metadata(store.path_for(&id).expect("path"))
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        let dir_mode = std::fs::metadata(dir.path().join("credentials"))
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
    }
}

#[test]
fn overwrite_replaces_atomically_and_delete_is_idempotent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = ProviderCredentialStore::new(dir.path());
    let id = instance_id("claude-work");
    store.write(&id, b"one").expect("write one");
    store.write(&id, b"two").expect("write two");
    assert_eq!(store.read(&id).expect("read"), Some(b"two".to_vec()));
    assert!(store.delete(&id).expect("delete"));
    assert!(!store.delete(&id).expect("delete again"));
    assert_eq!(store.read(&id).expect("read missing"), None);
}

#[test]
fn restore_recreates_or_removes_previous_snapshot() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = ProviderCredentialStore::new(dir.path());
    let id = instance_id("antigravity-work");
    store.write(&id, b"old").expect("write");
    store.restore(&id, Some(b"restored")).expect("restore");
    assert_eq!(store.read(&id).expect("read"), Some(b"restored".to_vec()));
    store.restore(&id, None).expect("remove");
    assert_eq!(store.read(&id).expect("read missing"), None);
}
