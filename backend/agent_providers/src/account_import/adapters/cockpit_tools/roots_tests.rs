use std::fs;

use serde_json::json;

use super::*;
use crate::account_import::AccountImportSourceKind;

fn write_pointer(home: &Path, declared: &str) {
    fs::write(
        home.join(DATA_ROOT_POINTER_FILE),
        serde_json::to_vec(&json!({ "dataRoot": declared })).expect("json"),
    )
    .expect("write");
}

#[test]
fn an_explicit_directory_wins_over_every_other_probe_step() {
    let dir = tempfile::tempdir().expect("temp dir");
    let home = dir.path();
    let explicit = home.join("chosen");
    fs::create_dir_all(&explicit).expect("dir");
    fs::create_dir_all(home.join(DEFAULT_DATA_ROOT_DIR)).expect("dir");
    write_pointer(home, &home.join("pointed").to_string_lossy());

    let roots = AccountImportSourceRoots::probe(home, Some(&explicit));
    assert_eq!(roots.shared.as_deref(), Some(explicit.as_path()));
    assert_eq!(roots.origin, Some(RootOrigin::Explicit));
}

#[test]
fn the_pointer_file_redirects_to_its_declared_absolute_root() {
    let dir = tempfile::tempdir().expect("temp dir");
    let home = dir.path();
    let declared = home.join("elsewhere").join("store");
    fs::create_dir_all(&declared).expect("dir");
    fs::create_dir_all(home.join(DEFAULT_DATA_ROOT_DIR)).expect("dir");
    write_pointer(home, &declared.to_string_lossy());

    let roots = AccountImportSourceRoots::probe(home, None);
    assert_eq!(roots.shared.as_deref(), Some(declared.as_path()));
    assert_eq!(roots.origin, Some(RootOrigin::PointerFile));
}

#[test]
fn a_pointer_naming_a_missing_or_relative_root_is_ignored() {
    let dir = tempfile::tempdir().expect("temp dir");
    let home = dir.path();
    fs::create_dir_all(home.join(DEFAULT_DATA_ROOT_DIR)).expect("dir");
    write_pointer(home, "relative/store");

    let roots = AccountImportSourceRoots::probe(home, None);
    assert_eq!(
        roots.shared.as_deref(),
        Some(home.join(DEFAULT_DATA_ROOT_DIR).as_path())
    );
    assert_eq!(roots.origin, Some(RootOrigin::DefaultDirectory));
}

#[test]
fn the_legacy_directory_is_the_last_resort() {
    let dir = tempfile::tempdir().expect("temp dir");
    let home = dir.path();
    fs::create_dir_all(home.join(LEGACY_DATA_ROOT_DIR)).expect("dir");

    let roots = AccountImportSourceRoots::probe(home, None);
    assert_eq!(
        roots.shared.as_deref(),
        Some(home.join(LEGACY_DATA_ROOT_DIR).as_path())
    );
    assert_eq!(roots.origin, Some(RootOrigin::LegacyDirectory));
}

#[test]
fn a_machine_with_no_store_resolves_nothing_instead_of_failing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let roots = AccountImportSourceRoots::probe(dir.path(), None);
    assert!(roots.shared.is_none());
    assert!(roots.origin.is_none());
}

#[test]
fn a_per_source_directory_narrows_a_shared_root() {
    let dir = tempfile::tempdir().expect("temp dir");
    let shared = dir.path().join("shared");
    let codex = dir.path().join("codex-only");
    fs::create_dir_all(&shared).expect("dir");
    fs::create_dir_all(&codex).expect("dir");

    let roots = AccountImportSourceRoots {
        codex: Some(codex.clone()),
        shared: Some(shared.clone()),
        ..AccountImportSourceRoots::default()
    };
    assert_eq!(
        roots.root_for(AccountImportSourceKind::Codex),
        Some(codex.as_path())
    );
    assert_eq!(
        roots.root_for(AccountImportSourceKind::Claude),
        Some(shared.as_path())
    );
}
