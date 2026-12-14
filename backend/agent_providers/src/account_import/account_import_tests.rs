use std::path::{Path, PathBuf};

use agent_contracts::{DriverKind, ProviderInstanceConfig, ProviderInstanceId, StorageLayout};
use chrono::Utc;
use serde_json::json;

use super::*;
use crate::{domain::ProviderInstanceRecord, test_support::sandbox_anchors};

const ADAPTER_ID: &str = "cockpit_tools";

fn write_json(path: &Path, value: serde_json::Value) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    std::fs::write(path, serde_json::to_vec_pretty(&value).expect("json")).expect("write");
}

/// A source root laid out the way the real store writes one: a single shared root holding
/// each engine's index beside a shared `accounts/` detail directory.
fn fixture(root: &Path) -> PathBuf {
    write_json(
        &root.join("codex_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"acc_one","email":"one@example.com"}]}),
    );
    write_json(
        &root.join("accounts/acc_one.json"),
        json!({
            "id":"acc_one",
            "email":"one@example.com",
            "auth_mode":"chatgpt",
            "access_token":"super-secret-token-value"
        }),
    );

    write_json(
        &root.join("claude_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"claude_acc","email":"claude@example.com"}]}),
    );
    write_json(
        &root.join("accounts/claude_acc.json"),
        json!({
            "id":"claude_acc",
            "email":"claude@example.com",
            "auth_mode":"oauth",
            "access_token":"super-secret-token-value"
        }),
    );

    root.to_path_buf()
}

/// A source root whose single account declares **no mailbox at all**, so the candidate can only
/// be anchored on the store's own external account key.
fn key_only_fixture(root: &Path) -> PathBuf {
    write_json(
        &root.join("codex_accounts.json"),
        json!({"version":"1.0","accounts":[{"id":"key_only"}]}),
    );
    write_json(
        &root.join("accounts/key_only.json"),
        json!({
            "id":"key_only",
            "auth_mode":"chatgpt",
            "access_token":"super-secret-token-value"
        }),
    );

    root.to_path_buf()
}

fn discover(root: &Path) -> AccountImportDiscovery {
    let service = AccountImportService::new(sandbox_anchors(root));
    let probed = service
        .probe(ADAPTER_ID, Some(root))
        .expect("cockpit_tools is registered");
    service.discover(ADAPTER_ID, &probed).expect("discover")
}

fn existing(id: &str, driver: DriverKind, account: Option<&str>) -> ProviderInstanceRecord {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("id"), driver);
    config.account_identifier = account.map(str::to_string);
    ProviderInstanceRecord::new(config, Utc::now())
}

/// A persisted row that already carries an import provenance string.
fn imported(
    id: &str,
    driver: DriverKind,
    account: &str,
    auth_method: &str,
    import_source: &str,
) -> ProviderInstanceRecord {
    let mut config =
        ProviderInstanceConfig::new(ProviderInstanceId::parse(id).expect("id"), driver);
    config.account_identifier = Some(account.to_string());
    config.auth_method = Some(auth_method.to_string());
    config.import_source = Some(import_source.to_string());
    ProviderInstanceRecord::new(config, Utc::now())
}

#[test]
fn discovers_external_accounts_without_writing_to_the_source() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let snapshot_path = root.join("accounts/acc_one.json");
    let before = std::fs::read(&snapshot_path).expect("before");

    let discovery = discover(&root);
    assert_eq!(discovery.candidates.len(), 2);

    let codex = discovery
        .candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "acc_one")
        .expect("codex account");
    assert_eq!(codex.adapter_id, ADAPTER_ID);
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
    let root = fixture(dir.path());
    let discovery = discover(&root);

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
fn persisted_provenance_is_namespaced_by_adapter_engine_and_fingerprint() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let discovery = discover(&root);

    for candidate in &discovery.candidates {
        let import_source = candidate.import_source();
        assert_eq!(
            import_source,
            format!(
                "{ADAPTER_ID}:{}:{}",
                candidate.source_kind.as_str(),
                candidate.source_fingerprint
            )
        );
        let parsed = parse_import_source(&import_source).expect("three-segment provenance");
        assert_eq!(parsed.adapter_id, Some(ADAPTER_ID));
    }
}

#[test]
fn a_second_import_of_an_unchanged_source_is_already_up_to_date() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    // First pass: nothing exists yet.
    let first = service.preview(discovery.clone(), &[]);
    assert_eq!(first.new_count, 2);
    assert_eq!(first.refreshable_count, 0);

    // Second pass against rows that already carry this import's provenance.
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
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    let mut stale = discovery.candidates[0].to_config();
    stale.import_source = Some(format!("{ADAPTER_ID}:codex:0000"));
    let persisted = vec![ProviderInstanceRecord::new(stale, Utc::now())];

    let preview = service.preview(discovery, &persisted);
    assert_eq!(preview.refreshable_count, 1);
}

#[test]
fn the_same_mailbox_on_two_engines_is_imported_without_a_conflict() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    // A Claude row already holds `one@example.com`, which the Codex candidate also uses.
    let persisted = vec![imported(
        "claude-first",
        DriverKind::Claude,
        "one@example.com",
        "oauth",
        &format!("{ADAPTER_ID}:claude:whatever"),
    )];
    let preview = service.preview(discovery, &persisted);

    let codex = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "acc_one")
        .expect("codex candidate");
    assert_eq!(
        codex.status,
        AccountImportItemStatus::New,
        "one mailbox on two engines is two independent accounts"
    );
    assert_eq!(preview.conflict_count, 0);
}

#[test]
fn one_engine_may_hold_an_oauth_and_an_api_key_account_for_the_same_mailbox() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    // The Codex row already holds this mailbox as an API key, not an OAuth login.
    let persisted = vec![imported(
        "codex-api-key",
        DriverKind::Codex,
        "one@example.com",
        "api_key",
        &format!("{ADAPTER_ID}:codex:whatever"),
    )];
    let preview = service.preview(discovery, &persisted);

    let codex = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "acc_one")
        .expect("codex candidate");
    assert_eq!(
        codex.status,
        AccountImportItemStatus::New,
        "two credential shapes on one engine are two accounts that must coexist"
    );
    assert_eq!(preview.conflict_count, 0);
}

#[test]
fn the_same_credential_from_a_different_source_is_a_conflict() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    // Another adapter already owns this exact engine + credential anchor.
    let persisted = vec![imported(
        "codex-from-elsewhere",
        DriverKind::Codex,
        "one@example.com",
        "oauth",
        "other_source:codex:whatever",
    )];
    let preview = service.preview(discovery, &persisted);

    let codex = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "acc_one")
        .expect("codex candidate");
    assert_eq!(codex.status, AccountImportItemStatus::Conflict);
    assert!(
        codex
            .message
            .as_deref()
            .is_some_and(|message| message.contains("other_source")),
        "the conflict must name the source that already owns the credential: {:?}",
        codex.message
    );
}

#[test]
fn a_row_still_on_the_historical_two_segment_provenance_refreshes_instead_of_conflicting() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);
    let candidate = discovery
        .candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "acc_one")
        .expect("codex candidate");

    // The exact value a build before adapter namespacing would have written.
    let legacy = format!(
        "{}:{}",
        candidate.source_kind.as_str(),
        candidate.source_fingerprint
    );
    let persisted = vec![imported(
        "acc_one",
        DriverKind::Codex,
        "one@example.com",
        "oauth",
        &legacy,
    )];
    let preview = service.preview(discovery, &persisted);

    let codex = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "acc_one")
        .expect("codex candidate");
    assert_eq!(
        codex.status,
        AccountImportItemStatus::Refreshable,
        "a legacy row migrates once; it must never be mistaken for a cross-source conflict"
    );
    assert_eq!(preview.conflict_count, 0);
}

#[test]
fn a_hand_created_row_is_never_silently_overwritten_by_an_import() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    // A row the user created by hand: same instance id, same engine, but no provenance and no
    // account identifier, so nothing on it can prove it is this external account.
    let persisted = vec![existing("acc_one", DriverKind::Codex, None)];
    let preview = service.preview(discovery, &persisted);

    let codex = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "acc_one")
        .expect("codex candidate");
    assert_eq!(
        codex.status,
        AccountImportItemStatus::Conflict,
        "an unanchored hand-created row must never be re-pointed at an external store"
    );
    assert_ne!(codex.status, AccountImportItemStatus::Refreshable);
    assert_eq!(preview.refreshable_count, 0);
}

#[test]
fn a_reimport_of_an_external_key_anchored_account_stays_idempotent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = key_only_fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    let candidate = discovery
        .candidates
        .iter()
        .find(|candidate| candidate.instance_id.as_str() == "key_only")
        .expect("external-key anchored candidate");
    assert!(
        candidate.account_identifier.is_none(),
        "this fixture deliberately declares no mailbox"
    );
    assert!(
        candidate.credential_fingerprint().is_some(),
        "the store's own key must still anchor the account"
    );

    let persisted = vec![ProviderInstanceRecord::new(
        candidate.to_config(),
        Utc::now(),
    )];
    let preview = service.preview(discovery, &persisted);

    let item = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "key_only")
        .expect("candidate item");
    assert_eq!(
        item.status,
        AccountImportItemStatus::AlreadyUpToDate,
        "an account anchored only on the store's own key must still re-import as a no-op"
    );
    assert_eq!(preview.conflict_count, 0);
}

#[test]
fn an_external_key_anchored_account_owned_by_another_source_is_a_conflict() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = key_only_fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    // Another adapter already imported this account. The persisted row cannot rebuild the
    // candidate's fingerprint, so only the instance id can match — and that must still report
    // the cross-source collision instead of silently refreshing the row.
    let mut from_elsewhere = discovery.candidates[0].clone();
    from_elsewhere.adapter_id = "other_source".to_string();
    let persisted = vec![ProviderInstanceRecord::new(
        from_elsewhere.to_config(),
        Utc::now(),
    )];

    let preview = service.preview(discovery, &persisted);
    let item = preview
        .items
        .iter()
        .find(|item| item.instance_id.as_str() == "key_only")
        .expect("candidate item");
    assert_eq!(
        item.status,
        AccountImportItemStatus::Conflict,
        "a second source claiming an already-imported account must never overwrite it"
    );
    assert!(
        item.message
            .as_deref()
            .is_some_and(|message| message.contains("other_source")),
        "the conflict must name the source that already owns the credential: {:?}",
        item.message
    );
}

#[test]
fn an_instance_id_owned_by_another_driver_is_a_conflict() {
    let dir = tempfile::tempdir().expect("temp dir");
    let root = fixture(dir.path());
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let discovery = discover(&root);

    let persisted = vec![existing("acc_one", DriverKind::Antigravity, None)];
    let preview = service.preview(discovery, &persisted);
    assert_eq!(preview.conflict_count, 1);
    assert_eq!(preview.new_count, 1);
}

#[test]
fn a_missing_source_directory_discovers_nothing_instead_of_failing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service = AccountImportService::new(sandbox_anchors(dir.path()));
    let missing = dir.path().join("does-not-exist");
    let probed = service.probe(ADAPTER_ID, Some(&missing)).expect("probe");
    let discovery = service.discover(ADAPTER_ID, &probed).expect("discover");

    assert!(discovery.candidates.is_empty());
    assert!(discovery.unreadable.is_empty());
}

#[test]
fn an_unknown_adapter_id_is_refused_rather_than_silently_reading_nothing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let service = AccountImportService::new(sandbox_anchors(dir.path()));

    assert!(service.probe("no_such_adapter", None).is_err());
    assert!(service.adapter("no_such_adapter").is_none());
}

#[test]
fn the_registry_ships_the_built_in_source_and_declares_it_read_only() {
    let registry = default_registry();
    assert!(!registry.is_empty());

    let descriptor = registry
        .descriptors()
        .into_iter()
        .find(|descriptor| descriptor.adapter_id == ADAPTER_ID)
        .expect("the built-in adapter is registered");
    assert!(descriptor.capabilities.read_only);
    assert!(!descriptor.supported_drivers.is_empty());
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
