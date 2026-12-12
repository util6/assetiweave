use std::path::Path;

use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId, StorageLayout};
use chrono::Utc;
use serde_json::json;

use super::*;
use crate::{domain::ProviderInstanceRecord, test_support::sandbox_anchors};

fn write_json(path: &Path, value: serde_json::Value) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, serde_json::to_vec_pretty(&value).expect("json")).expect("write");
}

fn fixture(root: &Path) -> AccountImportSourceRoots {
    let codex = root.join("codex");
    write_json(
        &codex.join("codex_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"acc_one","email":"one@example.com"}]}),
    );
    write_json(
        &codex.join("accounts/acc_one.json"),
        json!({
            "id":"acc_one",
            "email":"one@example.com",
            "auth_mode":"chatgpt",
            "access_token":"super-secret-token-value"
        }),
    );

    let claude = root.join("claude");
    write_json(
        &claude.join("claude_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"claude_acc","email":"claude@example.com"}]}),
    );
    write_json(
        &claude.join("accounts/claude_acc.json"),
        json!({
            "id":"claude_acc",
            "email":"claude@example.com",
            "auth_mode":"oauth",
            "access_token":"super-secret-token-value"
        }),
    );

    AccountImportSourceRoots::new(Some(codex), Some(claude), None, None)
}

fn discover(root: &Path, roots: &AccountImportSourceRoots) -> AccountImportDiscovery {
    AccountImportService::new(sandbox_anchors(root))
        .discover(roots)
        .expect("discover")
}

fn existing(id: &str, driver: DriverKind, account: Option<&str>) -> ProviderInstanceRecord {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("id"), driver);
    config.account_identifier = account.map(str::to_string);
    ProviderInstanceRecord::new(config, Utc::now())
}

#[test]
fn discovers_external_accounts_without_writing_to_the_source() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots = fixture(dir.path());
    let snapshot_path = roots
        .codex
        .as_ref()
        .expect("codex root")
        .join("accounts/acc_one.json");
    let before = std::fs::read(&snapshot_path).expect("before");

    let discovery = discover(dir.path(), &roots);
    assert_eq!(discovery.candidates.len(), 2);

    let codex = discovery
        .candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "acc_one")
        .expect("codex account");
    assert_eq!(codex.driver, DriverKind::Codex);
    assert_eq!(codex.source_kind, AccountImportSourceKind::Codex);
    assert_eq!(codex.account_identifier.as_deref(), Some("one@example.com"));
    assert_eq!(codex.auth_method.as_deref(), Some("oauth"));
    assert!(codex.credential.is_some());
    assert!(
        !format!("{codex:?}").contains("super-secret-token-value"),
        "the raw snapshot must never reach Debug output"
    );

    let after = std::fs::read(&snapshot_path).expect("after");
    assert_eq!(before, after, "discovery must be strictly read-only");
}

#[test]
fn imported_candidates_always_declare_the_managed_overlay_layout() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots = fixture(dir.path());
    let discovery = discover(dir.path(), &roots);

    for candidate in &discovery.candidates {
        let config = candidate.to_config();
        assert_eq!(
            config.storage_layout,
            StorageLayout::AuthOverlay,
            "an imported account must never inherit the constructor default implicitly"
        );
        assert!(
            config.import_source.is_some(),
            "the provenance fingerprint must be persisted so a re-import is a no-op"
        );
        assert!(
            config.shared_home_dir.is_some() && config.isolated_dir.is_some(),
            "an AuthOverlay instance needs both halves or the driver falls back to the native slot"
        );
    }
}

#[test]
fn a_second_import_of_an_unchanged_source_is_already_up_to_date() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(dir.path(), &roots);

    // First pass: nothing exists yet.
    let first = service.preview(discovery.clone(), &[]);
    assert_eq!(first.new_count, 2);
    assert_eq!(first.refreshable_count, 0);

    // Second pass against rows that already carry this import's fingerprint.
    let persisted: Vec<ProviderInstanceRecord> = discovery
        .candidates
        .iter()
        .map(|candidate| ProviderInstanceRecord::new(candidate.to_config(), Utc::now()))
        .collect();
    let second = service.preview(discovery, &persisted);
    assert_eq!(second.new_count, 0);
    assert_eq!(second.refreshable_count, 0);
    assert_eq!(second.already_up_to_date_count, 2);
    assert_eq!(second.skipped_count(), 2);
}

#[test]
fn a_moved_upstream_snapshot_reads_as_refreshable() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(dir.path(), &roots);

    let mut stale = discovery.candidates[0].to_config();
    stale.import_source = Some("codex:0000".to_string());
    let persisted = vec![ProviderInstanceRecord::new(stale, Utc::now())];

    let preview = service.preview(discovery, &persisted);
    assert_eq!(preview.refreshable_count, 1);
}

#[test]
fn an_instance_id_owned_by_another_driver_is_a_conflict() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(dir.path(), &roots);

    let persisted = vec![existing("acc_one", DriverKind::Antigravity, None)];
    let preview = service.preview(discovery, &persisted);
    assert_eq!(preview.conflict_count, 1);
    assert_eq!(preview.new_count, 1);
}

#[test]
fn a_missing_source_directory_discovers_nothing_instead_of_failing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots =
        AccountImportSourceRoots::new(Some(dir.path().join("does-not-exist")), None, None, None);
    let discovery = discover(dir.path(), &roots);
    assert!(discovery.candidates.is_empty());
    assert!(discovery.unreadable.is_empty());
}

#[test]
fn account_identifiers_that_could_escape_the_source_are_rejected() {
    assert!(is_safe_identifier("acc_one"));
    assert!(is_safe_identifier("acc-one.json"));
    assert!(!is_safe_identifier(""));
    assert!(!is_safe_identifier("../escape"));
    assert!(!is_safe_identifier("nested/acc"));
    assert!(!is_safe_identifier("back\\slash"));
}
