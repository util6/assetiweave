use super::*;
use crate::backend::domain::{
    AccountAuthType, CredentialCookie, CredentialCookieJar, OAuthCredential,
};
use std::collections::BTreeMap;

fn fixture_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-credentials-{label}-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&root).expect("create fixture root");
    root
}

fn cookie_snapshot() -> AccountCredentialSnapshot {
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);
    snapshot.user_agent = Some("Mozilla/5.0".to_string());
    snapshot.cookie_jar = Some(CredentialCookieJar {
        cookies: vec![CredentialCookie {
            name: "session".to_string(),
            value: "secret-token".to_string(),
            domain: "chatgpt.com".to_string(),
            path: Some("/".to_string()),
            expires_at: None,
            http_only: true,
            secure: true,
            same_site: None,
        }],
    });
    snapshot
}

#[test]
fn writes_and_reads_versioned_snapshot_round_trip() {
    let root = fixture_root("roundtrip");
    let store = AccountCredentialStore::new(root.join(ACCOUNT_CREDENTIALS_DIR_NAME));
    assert!(store.read("acc-1").unwrap().is_none());

    let mut snapshot = cookie_snapshot();
    snapshot.oauth = Some(OAuthCredential {
        access_token: "at".to_string(),
        refresh_token: Some("rt".to_string()),
        expires_at: Some("2026-12-01T00:00:00Z".to_string()),
        scopes: vec!["chat".to_string()],
    });
    snapshot
        .env_overrides
        .insert("OPENAI_BASE_URL".to_string(), "https://api".to_string());
    store.write("acc-1", &snapshot).unwrap();

    let loaded = store.read("acc-1").unwrap().expect("snapshot exists");
    assert_eq!(loaded, snapshot);
    assert_eq!(
        store.path_for("acc-1").unwrap().file_name().unwrap(),
        "acc-1.json"
    );
}

#[test]
fn overwriting_is_atomic_and_leaves_no_temp_files() {
    let root = fixture_root("overwrite");
    let credentials = root.join(ACCOUNT_CREDENTIALS_DIR_NAME);
    let store = AccountCredentialStore::new(&credentials);

    let mut first = cookie_snapshot();
    first.user_agent = Some("first".to_string());
    store.write("acc-1", &first).unwrap();

    let mut second = cookie_snapshot();
    second.user_agent = Some("second".to_string());
    store.write("acc-1", &second).unwrap();

    let loaded = store.read("acc-1").unwrap().expect("snapshot exists");
    assert_eq!(loaded.user_agent.as_deref(), Some("second"));
    let leftovers: Vec<_> = fs::read_dir(&credentials)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "temporary files must be renamed away");
}

#[cfg(unix)]
#[test]
fn credential_files_and_directory_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let root = fixture_root("modes");
    let credentials = root.join(ACCOUNT_CREDENTIALS_DIR_NAME);
    let store = AccountCredentialStore::new(&credentials);
    store.write("acc-1", &cookie_snapshot()).unwrap();

    let dir_mode = fs::metadata(&credentials).unwrap().permissions().mode() & 0o777;
    let file_mode = fs::metadata(store.path_for("acc-1").unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700);
    assert_eq!(file_mode, 0o600);
}

#[test]
fn delete_is_idempotent_and_missing_credentials_read_as_none() {
    let store = AccountCredentialStore::new(fixture_root("delete"));
    assert!(store.read("acc-missing").unwrap().is_none());
    assert!(!store.delete("acc-missing").unwrap());

    store.write("acc-1", &cookie_snapshot()).unwrap();
    assert!(store.delete("acc-1").unwrap());
    assert!(store.read("acc-1").unwrap().is_none());
    assert!(!store.delete("acc-1").unwrap());
}

#[test]
fn rejects_path_traversal_account_ids() {
    let store = AccountCredentialStore::new(fixture_root("traversal"));
    for invalid in ["", "../escape", "a/b", "a\\b", ".", "..", "acc 1"] {
        assert!(
            store.write(invalid, &cookie_snapshot()).is_err(),
            "account id {invalid:?} must be rejected"
        );
    }
}

#[test]
fn corrupt_or_future_snapshots_fail_loudly() {
    let credentials = fixture_root("corrupt").join(ACCOUNT_CREDENTIALS_DIR_NAME);
    let store = AccountCredentialStore::new(&credentials);
    fs::create_dir_all(&credentials).unwrap();
    let path = store.path_for("acc-1").unwrap();

    fs::write(&path, b"not-json").unwrap();
    assert!(store.read("acc-1").is_err());

    let mut future = serde_json::to_value(cookie_snapshot()).unwrap();
    future["version"] = serde_json::json!(99);
    fs::write(&path, serde_json::to_vec(&future).unwrap()).unwrap();
    let error = store.read("acc-1").unwrap_err();
    assert!(error.contains("unsupported"));
}

#[test]
fn acp_credentials_share_the_same_envelope() {
    let store = AccountCredentialStore::new(fixture_root("acp"));
    let mut snapshot = AccountCredentialSnapshot::new(AccountAuthType::ApiKey);
    snapshot.api_key = Some("sk-ant".to_string());
    let mut env = BTreeMap::new();
    env.insert(
        "ANTHROPIC_BASE_URL".to_string(),
        "https://proxy".to_string(),
    );
    snapshot.env_overrides = env;
    store.write("acp-1", &snapshot).unwrap();
    let loaded = store.read("acp-1").unwrap().unwrap();
    assert_eq!(loaded.auth_type, AccountAuthType::ApiKey);
    assert_eq!(loaded.api_key.as_deref(), Some("sk-ant"));
    assert_eq!(
        loaded
            .env_overrides
            .get("ANTHROPIC_BASE_URL")
            .map(String::as_str),
        Some("https://proxy")
    );
}
