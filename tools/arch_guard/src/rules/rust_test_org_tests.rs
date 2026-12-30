use std::fs;
use std::path::Path;

use super::{
    check_rust_test_org, check_rust_test_org_in_snapshot, scan_inline_unit_tests_in_ast,
    LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST,
};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_satisfies_rust_test_org_policy() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_rust_test_org(&snapshot);
    assert!(report.scanned_files > 0);
    assert!(
        report.violations.is_empty(),
        "unexpected rust_test_org violations: {:?}",
        report.violations
    );
    assert!(LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST.is_empty());
}

#[test]
fn rejects_new_unmirrored_tests_rs() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/skills/src/service/tests.rs",
        "#[test]\nfn ok() {}\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_rust_test_org_in_snapshot(&snapshot, &[], false);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].rule, "no-new-unmirrored-tests-rs");
    assert!(report.violations[0].message.contains("service_tests.rs"));
}

#[test]
fn rejects_inline_cfg_test_mod_with_test_or_tokio_test() {
    let sample = r#"
pub fn add(a: i32, b: i32) -> i32 { a + b }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bad() { assert_eq!(add(1, 2), 3); }
}

#[cfg(test)]
mod async_tests {
    #[tokio::test]
    async fn bad_async() {}
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_inline_unit_tests_in_ast(&ast, "backend/skills/src/math.rs");
    assert_eq!(violations.len(), 2, "violations: {:?}", violations);
    assert_eq!(violations[0].rule, "no-inline-unit-tests");
    assert!(violations[0].message.contains("math_tests.rs"));
    assert_eq!(violations[1].rule, "no-inline-unit-tests");
}

#[test]
fn allows_cfg_test_helper_modules_without_test_functions() {
    let sample = r#"
#[cfg(test)]
pub(crate) mod faults {
    use std::cell::Cell;
    thread_local! {
        static FAIL: Cell<bool> = const { Cell::new(false) };
    }
    pub(crate) fn arm() { FAIL.with(|f| f.set(true)); }
}

#[cfg(test)]
#[path = "artifact_swap_tests.rs"]
mod tests;
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations =
        scan_inline_unit_tests_in_ast(&ast, "backend/plugin_manager/src/artifact_swap.rs");
    assert!(violations.is_empty(), "violations: {:?}", violations);
}

#[test]
fn rejects_directory_module_tests_rs_even_next_to_mirrored_sibling() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/asset_core/src/runtime/runtime_tests.rs",
        "#[test]\nfn ok() {}\n",
    );
    write_file(
        temp.path(),
        "backend/asset_core/src/runtime/tests.rs",
        "#[test]\nfn legacy() {}\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_rust_test_org_in_snapshot(&snapshot, &[], false);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].rule, "no-new-unmirrored-tests-rs");
    assert_eq!(
        report.violations[0].file,
        "backend/asset_core/src/runtime/tests.rs"
    );
    assert!(report.violations[0].message.contains("runtime_tests.rs"));
}

#[test]
fn detects_stale_unmirrored_tests_allowlist_entry() {
    let temp = tempfile::tempdir().expect("tempdir");
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report =
        check_rust_test_org_in_snapshot(&snapshot, &["backend/asset_core/src/old/tests.rs"], true);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(
        report.violations[0].rule,
        "stale-unmirrored-tests-allowlist"
    );
}

#[test]
fn does_not_exempt_spoofed_non_test_file_with_inline_tests() {
    let temp = tempfile::tempdir().expect("tempdir");
    // Not matching *_tests.rs and not mounted behind #[cfg(test)]
    write_file(
        temp.path(),
        "backend/skills/src/math_impl.rs",
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn bad() {}\n}\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_rust_test_org_in_snapshot(&snapshot, &[], false);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].rule, "no-inline-unit-tests");
}
