//! Full-fixture coverage for the read-only external account adapters.
//!
//! The load-bearing assertion in this file is the round-trip proof: a complete external data
//! root is snapshotted (path, length, SHA-256, mtime) before and after a discovery pass, and
//! the two snapshots must be identical. Every feature the ticket calls out is exercised in the
//! same fixture so the proof covers all of them at once.

use std::{collections::BTreeMap, fs, path::Path, time::SystemTime};

use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::*;
use crate::account_import::AccountImportAdapter;
use crate::test_support::sandbox_anchors;

const KEY: [u8; 32] = [7u8; 32];
const NONCE: [u8; 12] = [3u8; 12];

fn seal(plaintext: &[u8]) -> Vec<u8> {
    Aes256Gcm::new_from_slice(&KEY)
        .expect("key")
        .encrypt(Nonce::from_slice(&NONCE), plaintext)
        .expect("seal")
}

fn envelope(plaintext: &Value) -> Value {
    json!({
        "version": 1,
        "alg": "AES-256-GCM",
        "nonce": STANDARD.encode(NONCE),
        "ciphertext": STANDARD.encode(seal(plaintext.to_string().as_bytes())),
    })
}

fn legacy_token(plaintext: &Value) -> String {
    let mut blob = NONCE.to_vec();
    blob.extend_from_slice(&seal(plaintext.to_string().as_bytes()));
    STANDARD.encode(blob)
}

fn write(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, serde_json::to_vec_pretty(value).expect("json")).expect("write");
}

fn write_raw(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, bytes).expect("write");
}

/// Builds the full external data root used by every test in this file.
fn fixture(root: &Path) {
    write_raw(&root.join("secure-account-storage.key"), &KEY);

    // --- Antigravity: root `accounts.json` index + `accounts/*.json` detail files.
    write(
        &root.join("accounts.json"),
        &json!({"version":"1.0","accounts":[
            {"id":"ag_one","email":"ag@example.com","plan":"pro"},
            {"id":"ag_pending","email":"pending@example.com","pending_oauth":true}
        ]}),
    );
    write(
        &root.join("accounts/ag_one.json"),
        &json!({
            "id":"ag_one",
            "email":"ag@example.com",
            "auth_mode":"oauth",
            "secure_account_envelope": envelope(&json!({
                "client_id":"cid","client_secret":"csecret","refresh_token":"ag-refresh",
                "project_id":"proj"
            }))
        }),
    );
    write(
        &root.join("accounts/ag_pending.json"),
        &json!({"id":"ag_pending","email":"pending@example.com","pending_oauth":true}),
    );

    // --- Codex: legacy JSON index, one live account, one zcode row that must be ignored.
    write(
        &root.join("codex_accounts.json"),
        &json!({"accounts":[
            {"id":"cx_one","email":"cx@example.com","plan":"plus"},
            {"id":"cx_sealed","email":"sealed@example.com"},
            {"id":"cx_zcode","email":"z@example.com","platform":"zcode"}
        ]}),
    );
    write(
        &root.join("accounts/cx_one.json"),
        &json!({
            "id":"cx_one",
            "email":"cx@example.com",
            "auth_mode":"chatgpt",
            "token_encrypted": legacy_token(&json!({
                "access_token":"cx-access","refresh_token":"cx-refresh",
                "id_token":"cx-id","account_id":"cx-acct"
            }))
        }),
    );
    // The real store seals a whole per-account file into a top-level envelope.
    write(
        &root.join("codex_accounts/cx_sealed.json"),
        &top_level_envelope_file(
            "codex",
            &json!({
                "id":"cx_sealed",
                "email":"sealed@example.com",
                "auth_mode":"oauth",
                "tokens":{"access_token":"cx-sealed-access","refresh_token":"cx-sealed-refresh"}
            }),
        ),
    );

    // --- Claude Code: SQLite summary index, with the real store's bookkeeping table beside it.
    let claude_db = root.join("claude_accounts.sqlite");
    {
        let connection = Connection::open(&claude_db).expect("open");
        connection
            .execute_batch(
                "CREATE TABLE summaries (source INTEGER, position INTEGER, account_id TEXT, email TEXT, plan_type TEXT);
                 INSERT INTO summaries VALUES (0, 0, 'cl_one', 'cl@example.com', 'max');
                 CREATE TABLE account_index_state (singleton INTEGER, state TEXT);
                 INSERT INTO account_index_state VALUES (1, '{\"complete\":true}');",
            )
            .expect("seed");
    }
    write(
        &root.join("accounts/cl_one.json"),
        &json!({
            "id":"cl_one",
            "email":"cl@example.com",
            "auth_mode":"oauth",
            "secure_account_envelope": envelope(&json!({
                "access_token":"cl-access","refresh_token":"cl-refresh",
                "subscription_type":"max","expires_at":1_900_000_000
            }))
        }),
    );

    // --- CodeBuddy: international JSON index + domestic SQLite index.
    write(
        &root.join("codebuddy_accounts.json"),
        &json!({"accounts":[{"id":"cb_intl","email":"intl@example.com"}]}),
    );
    write(
        &root.join("accounts/cb_intl.json"),
        &json!({
            "id":"cb_intl",
            "email":"intl@example.com",
            "secure_account_envelope": envelope(&json!({
                "access_token":"cb-intl-access","refresh_token":"cb-intl-refresh","plan":"pro"
            }))
        }),
    );
    {
        let connection = Connection::open(root.join("codebuddy_cn_accounts.sqlite")).expect("open");
        connection
            .execute_batch(
                "CREATE TABLE accounts (id TEXT, email TEXT);
                 INSERT INTO accounts VALUES ('cb_cn','cn@example.com');",
            )
            .expect("seed");
    }
    write(
        &root.join("accounts/cb_cn.json"),
        &json!({
            "id":"cb_cn",
            "email":"cn@example.com",
            "secure_account_envelope": envelope(&json!({
                "access_token":"cb-cn-access","refresh_token":"cb-cn-refresh"
            }))
        }),
    );

    // --- A zcode index that must never be opened at all.
    write(
        &root.join("zcode_accounts.json"),
        &json!({"accounts":[{"id":"zc_one","email":"zc@example.com"}]}),
    );
    write(
        &root.join("accounts/zc_one.json"),
        &json!({"id":"zc_one","email":"zc@example.com","access_token":"zc"}),
    );
}

/// Fingerprints every file below `root`: relative path, length, SHA-256 and mtime.
fn snapshot(root: &Path) -> BTreeMap<String, (u64, String, Option<SystemTime>)> {
    fn walk(
        root: &Path,
        dir: &Path,
        out: &mut BTreeMap<String, (u64, String, Option<SystemTime>)>,
    ) {
        for entry in fs::read_dir(dir).expect("read dir").filter_map(Result::ok) {
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .expect("relative")
                .to_string_lossy()
                .to_string();
            let metadata = fs::symlink_metadata(&path).expect("metadata");
            if metadata.is_dir() {
                out.insert(
                    format!("{relative}/"),
                    (0, String::new(), metadata.modified().ok()),
                );
                walk(root, &path, out);
            } else {
                let bytes = fs::read(&path).expect("read");
                let digest = Sha256::digest(&bytes);
                out.insert(
                    relative,
                    (
                        bytes.len() as u64,
                        digest.iter().map(|byte| format!("{byte:02x}")).collect(),
                        metadata.modified().ok(),
                    ),
                );
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

fn discover(root: &Path) -> crate::account_import::AccountImportDiscovery {
    let anchors = sandbox_anchors(root);
    let adapter = CockpitToolsAdapter;
    let probed = adapter.probe_root(root, Some(root));
    adapter.discover(&probed, &anchors).expect("discover")
}

#[test]
fn a_full_fixture_round_trip_leaves_the_source_directory_byte_identical() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);

    let before = snapshot(&root);
    assert!(before.contains_key("claude_accounts.sqlite"));

    let discovery = discover(&root);
    assert!(
        !discovery.candidates.is_empty(),
        "the fixture must produce candidates or the proof is vacuous"
    );

    let after = snapshot(&root);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "discovery must not create or remove a single file in the source directory"
    );
    for (path, (len, digest, mtime)) in &before {
        let (after_len, after_digest, after_mtime) = &after[path];
        assert_eq!(len, after_len, "length changed for {path}");
        assert_eq!(digest, after_digest, "content changed for {path}");
        assert_eq!(mtime, after_mtime, "mtime changed for {path}");
    }
}

#[test]
fn every_flagship_source_is_discovered_with_its_region_and_plan() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);

    let discovery = discover(&root);
    let by_id: BTreeMap<String, _> = discovery
        .candidates
        .iter()
        .map(|candidate| (candidate.instance_id.to_string(), candidate))
        .collect();

    let antigravity = by_id.get("ag_one").expect("antigravity account");
    assert_eq!(
        antigravity.source_kind,
        AccountImportSourceKind::Antigravity
    );
    assert_eq!(antigravity.plan_label.as_deref(), Some("pro"));
    assert_eq!(antigravity.auth_method.as_deref(), Some("oauth-personal"));

    let codex = by_id.get("cx_one").expect("codex account");
    assert_eq!(codex.source_kind, AccountImportSourceKind::Codex);
    assert_eq!(codex.auth_method.as_deref(), Some("oauth"));

    let claude = by_id.get("cl_one").expect("claude account");
    assert_eq!(claude.source_kind, AccountImportSourceKind::Claude);
    assert_eq!(claude.plan_label.as_deref(), Some("max"));

    let intl = by_id.get("cb_intl").expect("codebuddy international");
    assert_eq!(intl.region.as_deref(), Some("international"));
    let cn = by_id.get("cn-cb_cn").expect("codebuddy china");
    assert_eq!(cn.region.as_deref(), Some("china"));
}

#[test]
fn pending_oauth_cards_and_zcode_rows_are_never_offered() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);

    let discovery = discover(&root);
    let ids: Vec<String> = discovery
        .candidates
        .iter()
        .map(|candidate| candidate.instance_id.to_string())
        .collect();
    assert!(!ids.iter().any(|id| id.contains("pending")));
    assert!(!ids.iter().any(|id| id.contains("zcode")));
    assert!(!ids.iter().any(|id| id == "zc-one"));
}

#[test]
fn both_envelope_generations_decode_in_memory() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);

    let discovery = discover(&root);
    let secret_of = |id: &str| {
        discovery
            .candidates
            .iter()
            .find(|candidate| candidate.instance_id.as_str() == id)
            .and_then(|candidate| candidate.secret.clone())
            .unwrap_or_else(|| panic!("missing {id}"))
    };

    // `SecureAccountEnvelope` object.
    assert_eq!(secret_of("ag_one")["refresh_token"], json!("ag-refresh"));
    // Legacy `token_encrypted` blob.
    assert_eq!(secret_of("cx_one")["access_token"], json!("cx-access"));
    assert_eq!(secret_of("cl_one")["subscription_type"], json!("max"));
    // A per-account file that is itself the envelope.
    assert_eq!(
        secret_of("cx_sealed")["access_token"],
        json!("cx-sealed-access")
    );
}

#[test]
fn a_corrupt_primary_snapshot_falls_back_to_a_matching_bak() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);
    let detail = root.join("accounts/cx_one.json");
    write_raw(&detail, b"{ this is not json");
    write(
        &root.join("accounts/cx_one.json.bak"),
        &json!({
            "id":"cx_one",
            "email":"cx@example.com",
            "token_encrypted": legacy_token(&json!({"access_token":"cx-bak"}))
        }),
    );

    let discovery = discover(&root);
    let codex = discovery
        .candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "cx_one")
        .expect("codex account recovered from the backup");
    assert_eq!(
        codex.secret.as_ref().expect("secret")["access_token"],
        json!("cx-bak")
    );
}

#[test]
fn a_bak_that_describes_another_account_is_rejected() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);
    write_raw(&root.join("accounts/cx_one.json"), b"{ corrupt");
    write(
        &root.join("accounts/cx_one.json.bak"),
        &json!({
            "id":"a_different_account",
            "token_encrypted": legacy_token(&json!({"access_token":"wrong"}))
        }),
    );

    let discovery = discover(&root);
    assert!(
        !discovery
            .candidates
            .iter()
            .any(|candidate| candidate.instance_id.as_str() == "cx_one"),
        "a backup describing another account must never be adopted"
    );
}

#[test]
fn an_undecodable_credential_is_reported_instead_of_half_imported() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    fixture(&root);
    // No local key at all: the envelope cannot be opened without the OS keychain.
    fs::remove_file(root.join("secure-account-storage.key")).expect("remove key");

    let discovery = discover(&root);
    assert!(discovery.candidates.is_empty());
    assert!(
        !discovery.unreadable.is_empty(),
        "accounts that cannot be decoded read-only must be surfaced, not hidden"
    );
}

/// The real store seals a whole per-account file into a top-level `SecureAccountEnvelope`:
/// the account record is the *plaintext*, not a field beside the envelope.
fn top_level_envelope_file(kind: &str, plaintext: &Value) -> Value {
    json!({
        "version": 1,
        "kind": kind,
        "algorithm": "AES-256-GCM",
        "key_id": "local-secure-account-storage-v1",
        "nonce": STANDARD.encode(NONCE),
        "ciphertext": STANDARD.encode(seal(plaintext.to_string().as_bytes())),
    })
}

#[test]
fn a_per_account_file_that_is_itself_an_envelope_decodes_into_a_candidate() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    write_raw(&root.join("secure-account-storage.key"), &KEY);
    write(
        &root.join("codex_accounts.json"),
        &json!({"accounts":[{"id":"cx_sealed","email":"sealed@example.com"}]}),
    );
    write(
        &root.join("codex_accounts/cx_sealed.json"),
        &top_level_envelope_file(
            "codex",
            &json!({
                "id":"cx_sealed",
                "email":"sealed@example.com",
                "auth_mode":"chatgpt",
                "plan_type":"plus",
                "tokens":{"access_token":"cx-access","refresh_token":"cx-refresh"}
            }),
        ),
    );

    let discovery = discover(&root);
    assert!(
        discovery.unreadable.is_empty(),
        "a sealed per-account file must not be reported as unreadable: {:?}",
        discovery.unreadable
    );
    let codex = discovery
        .candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "cx_sealed")
        .expect("the sealed codex account");
    assert_eq!(
        codex.account_identifier.as_deref(),
        Some("sealed@example.com")
    );
    assert_eq!(codex.plan_label.as_deref(), Some("plus"));
    assert_eq!(codex.auth_method.as_deref(), Some("oauth"));
    // The nested token bundle is lifted so the native credential renderer can read it.
    let secret = codex.secret.as_ref().expect("secret");
    assert_eq!(secret["access_token"], json!("cx-access"));
    assert_eq!(secret["refresh_token"], json!("cx-refresh"));
}

#[test]
fn a_sealed_per_account_file_that_cannot_be_opened_is_reported_not_hidden() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    write(
        &root.join("codex_accounts.json"),
        &json!({"accounts":[{"id":"cx_sealed","email":"sealed@example.com"}]}),
    );
    write(
        &root.join("codex_accounts/cx_sealed.json"),
        &top_level_envelope_file("codex", &json!({"id":"cx_sealed","tokens":{}})),
    );

    let discovery = discover(&root);
    assert!(discovery.candidates.is_empty());
    assert_eq!(discovery.unreadable.len(), 1);
}

#[test]
fn a_sqlite_index_whose_account_table_is_not_the_first_account_named_table_still_reads() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    write_raw(&root.join("secure-account-storage.key"), &KEY);
    // The real store's index holds its accounts in `summaries` and keeps a one-row
    // `account_index_state` bookkeeping table next to it.
    {
        let connection = Connection::open(root.join("codex_accounts.sqlite")).expect("open");
        connection
            .execute_batch(
                "CREATE TABLE summaries (source INTEGER, position INTEGER, account_id TEXT, email TEXT);
                 INSERT INTO summaries VALUES (0, 0, 'cx_real', 'real@example.com');
                 CREATE TABLE account_index_state (singleton INTEGER, state TEXT);
                 INSERT INTO account_index_state VALUES (1, '{\"complete\":true}');",
            )
            .expect("seed");
    }
    write(
        &root.join("codex_accounts/cx_real.json"),
        &top_level_envelope_file(
            "codex",
            &json!({
                "id":"cx_real",
                "email":"real@example.com",
                "tokens":{"access_token":"cx-real-access"}
            }),
        ),
    );

    let discovery = discover(&root);
    assert!(
        discovery.unreadable.is_empty(),
        "unexpected unreadable: {:?}",
        discovery.unreadable
    );
    assert!(
        discovery
            .candidates
            .iter()
            .any(|candidate| candidate.instance_id.as_str() == "cx_real"),
        "the account table must be found even when a bookkeeping table is named first"
    );
}

#[test]
fn an_account_without_an_index_is_found_by_the_legacy_directory_scan() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = dir.path().join("data-root");
    write_raw(&root.join("secure-account-storage.key"), &KEY);
    write(
        &root.join("accounts/scan_only.json"),
        &json!({
            "id":"scan_only",
            "email":"scan@example.com",
            "secure_account_envelope": envelope(&json!({"access_token":"scan"}))
        }),
    );

    let discovery = discover(&root);
    assert!(discovery
        .candidates
        .iter()
        .any(|candidate| candidate.instance_id.as_str() == "scan_only"));
}

#[test]
fn reading_a_wal_mode_sqlite_index_leaves_the_source_directory_byte_identical() {
    let dir = tempfile::tempdir().expect("temp dir");
    // Include spaces and `#` in the path to exercise URI percent-encoding.
    let root = dir.path().join("data root #1");
    write_raw(&root.join("secure-account-storage.key"), &KEY);
    {
        let connection = Connection::open(root.join("codex_accounts.sqlite")).expect("open");
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE summaries (source INTEGER, position INTEGER, account_id TEXT, email TEXT);
                 INSERT INTO summaries VALUES (0, 0, 'cx_wal', 'wal@example.com');
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .expect("seed wal");
    }
    write(
        &root.join("codex_accounts/cx_wal.json"),
        &top_level_envelope_file(
            "codex",
            &json!({
                "id":"cx_wal",
                "email":"wal@example.com",
                "tokens":{"access_token":"cx-wal-access"}
            }),
        ),
    );
    assert!(
        !root.join("codex_accounts.sqlite-wal").exists()
            && !root.join("codex_accounts.sqlite-shm").exists(),
        "WAL sidecars must be absent before discovery"
    );

    let before = snapshot(&root);
    let discovery = discover(&root);
    assert!(
        discovery.unreadable.is_empty(),
        "unexpected unreadable: {:?}",
        discovery.unreadable
    );
    assert!(
        discovery
            .candidates
            .iter()
            .any(|candidate| candidate.instance_id.as_str() == "cx_wal"),
        "the WAL-mode SQLite index must still be discovered"
    );

    let after = snapshot(&root);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "WAL discovery must not create -wal/-shm or any file in the source directory"
    );
    for (path, (len, digest, mtime)) in &before {
        let (after_len, after_digest, after_mtime) = &after[path];
        assert_eq!(len, after_len, "length changed for {path}");
        assert_eq!(digest, after_digest, "content changed for {path}");
        assert_eq!(mtime, after_mtime, "mtime changed for {path}");
    }
}
