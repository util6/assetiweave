use std::fs;
use std::path::Path;

use super::{scan_integration_entries, ALLOWED_INTEGRATION_TEST_ENTRIES};

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_matches_integration_test_entry_allowlist() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (entries, report) =
        scan_integration_entries(&repo_root, ALLOWED_INTEGRATION_TEST_ENTRIES, true);
    assert!(
        report.violations.is_empty(),
        "unexpected integration test entries: {:?}",
        report.violations
    );
    let mut expected: Vec<String> = ALLOWED_INTEGRATION_TEST_ENTRIES
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    expected.sort();
    assert_eq!(entries, expected);
}

#[test]
fn rejects_unlisted_top_level_entry_and_subdir_main_while_allowing_submodules() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "Cargo.toml",
        "[workspace]\nmembers = [\n  \"backend/asset_service\",\n  \"backend/cli\",\n]\n",
    );
    write_file(
        temp.path(),
        "backend/asset_service/Cargo.toml",
        "[package]\nname = \"asset_service\"\n",
    );
    write_file(
        temp.path(),
        "backend/cli/Cargo.toml",
        "[package]\nname = \"cli\"\n",
    );

    write_file(
        temp.path(),
        "backend/asset_service/tests/integration_tests.rs",
        "",
    );
    write_file(
        temp.path(),
        "backend/asset_service/tests/integration_tests/sub.rs",
        "",
    );
    write_file(
        temp.path(),
        "backend/asset_service/tests/providers_live_verify.rs",
        "",
    );
    write_file(temp.path(), "backend/cli/tests/cli_tests.rs", "");
    write_file(temp.path(), "backend/cli/tests/cli_tests/sub_cli.rs", "");

    let (_, clean) = scan_integration_entries(temp.path(), ALLOWED_INTEGRATION_TEST_ENTRIES, false);
    assert!(clean.violations.is_empty(), "{:?}", clean.violations);

    write_file(
        temp.path(),
        "backend/asset_service/tests/rogue_integration_test.rs",
        "",
    );
    write_file(
        temp.path(),
        "backend/asset_service/tests/rogue_suite/main.rs",
        "",
    );

    let (_, dirty) = scan_integration_entries(temp.path(), ALLOWED_INTEGRATION_TEST_ENTRIES, false);
    let mut files: Vec<&str> = dirty.violations.iter().map(|v| v.file.as_str()).collect();
    files.sort();
    assert_eq!(
        files,
        vec![
            "backend/asset_service/tests/rogue_integration_test.rs",
            "backend/asset_service/tests/rogue_suite/main.rs",
        ]
    );
}

#[test]
fn discovers_newly_added_workspace_crate_dynamically() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "Cargo.toml",
        "[workspace]\nmembers = [\n  \"backend/asset_service\",\n  \"backend/skills\",\n]\n",
    );
    write_file(
        temp.path(),
        "backend/asset_service/Cargo.toml",
        "[package]\nname = \"asset_service\"\n",
    );
    write_file(
        temp.path(),
        "backend/skills/Cargo.toml",
        "[package]\nname = \"skills\"\n",
    );
    write_file(
        temp.path(),
        "backend/asset_service/tests/integration_tests.rs",
        "",
    );
    write_file(temp.path(), "backend/skills/tests/rogue_entry.rs", "");

    let (_, dirty) = scan_integration_entries(temp.path(), ALLOWED_INTEGRATION_TEST_ENTRIES, false);
    let files: Vec<&str> = dirty.violations.iter().map(|v| v.file.as_str()).collect();
    assert_eq!(files, vec!["backend/skills/tests/rogue_entry.rs"]);

    fs::remove_file(temp.path().join("backend/skills/tests/rogue_entry.rs")).unwrap();
    let (_, clean) = scan_integration_entries(temp.path(), ALLOWED_INTEGRATION_TEST_ENTRIES, false);
    assert!(clean.violations.is_empty());
}

#[test]
fn rejects_unlisted_cargo_toml_test_targets() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "Cargo.toml",
        "[workspace]\nmembers = [\n  \"backend/skills\",\n]\n",
    );
    write_file(
        temp.path(),
        "backend/skills/Cargo.toml",
        r#"[package]
name = "skills"

[[test]]
name = "custom_by_name"

[[test]]
name = "custom_by_path"
path = "alt_tests/runner.rs"
"#,
    );

    let (_, report) = scan_integration_entries(temp.path(), &[], false);
    let mut files: Vec<&str> = report.violations.iter().map(|v| v.file.as_str()).collect();
    files.sort();
    assert_eq!(
        files,
        vec![
            "backend/skills/alt_tests/runner.rs",
            "backend/skills/tests/custom_by_name.rs",
        ]
    );
}

#[test]
fn detects_stale_allowlist_entry() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(temp.path(), "Cargo.toml", "[workspace]\nmembers = []\n");

    let (_, report) = scan_integration_entries(
        temp.path(),
        &["backend/skills/tests/deleted_entry.rs"],
        true,
    );
    assert_eq!(report.violations.len(), 1);
    assert_eq!(
        report.violations[0].rule,
        "stale-integration-entry-allowlist"
    );
}
