use std::fs;
use std::path::Path;

use super::{cfg_mentions_test, has_exact_cfg_test_attr, WorkspaceSnapshot};

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn snapshot_discovers_files_and_marks_only_cfg_test_linked_test_files() {
    let temp = tempfile::tempdir().expect("tempdir");

    // 1. Legitimate #[cfg(test)] #[path = "foo_tests.rs"] mod tests;
    write_file(
        temp.path(),
        "backend/demo/src/foo.rs",
        r#"pub fn foo() {}
#[cfg(test)]
#[path = "foo_tests.rs"]
mod tests;
"#,
    );
    write_file(
        temp.path(),
        "backend/demo/src/foo_tests.rs",
        "#[test]\nfn ok() {}\n",
    );

    // 2. Spoofed filename with NO parent #[cfg(test)] link -> NOT test-only
    write_file(
        temp.path(),
        "backend/demo/src/spoof_tests.rs",
        "pub fn prod_bypass() {}\n",
    );

    // 3. Linked WITHOUT #[cfg(test)] -> NOT test-only
    write_file(
        temp.path(),
        "backend/demo/src/unconditional.rs",
        "#[path = \"unconditional_tests.rs\"]\nmod tests;\n",
    );
    write_file(
        temp.path(),
        "backend/demo/src/unconditional_tests.rs",
        "pub fn linked_in_prod() {}\n",
    );

    // 4. Directory module mod.rs linking <dir>_tests.rs behind #[cfg(test)]
    write_file(
        temp.path(),
        "backend/demo/src/cap/mod.rs",
        "#[cfg(test)]\n#[path = \"cap_tests.rs\"]\nmod tests;\n",
    );
    write_file(
        temp.path(),
        "backend/demo/src/cap/cap_tests.rs",
        "#[test]\nfn cap_ok() {}\n",
    );

    // 5. File inside desktop/src and tools/*/src are indexed too
    write_file(temp.path(), "desktop/src/lib.rs", "pub fn ui() {}\n");
    write_file(temp.path(), "tools/my_tool/src/main.rs", "fn main() {}\n");

    let snapshot = WorkspaceSnapshot::load(temp.path());

    assert!(
        snapshot
            .get("backend/demo/src/foo_tests.rs")
            .expect("foo_tests")
            .is_test_only
    );
    assert!(
        !snapshot
            .get("backend/demo/src/spoof_tests.rs")
            .expect("spoof_tests")
            .is_test_only
    );
    assert!(
        !snapshot
            .get("backend/demo/src/unconditional_tests.rs")
            .expect("unconditional_tests")
            .is_test_only
    );
    assert!(
        snapshot
            .get("backend/demo/src/cap/cap_tests.rs")
            .expect("cap_tests")
            .is_test_only
    );
    assert!(
        !snapshot
            .get("backend/demo/src/foo.rs")
            .expect("foo")
            .is_test_only
    );
    assert!(snapshot.get("desktop/src/lib.rs").is_some());
    assert!(snapshot.get("tools/my_tool/src/main.rs").is_some());

    // AST cache returns the exact same parsed object across calls
    let ast1 = snapshot
        .get("backend/demo/src/foo.rs")
        .unwrap()
        .ast()
        .unwrap() as *const syn::File;
    let ast2 = snapshot
        .get("backend/demo/src/foo.rs")
        .unwrap()
        .ast()
        .unwrap() as *const syn::File;
    assert_eq!(ast1, ast2);
}

#[test]
fn cfg_helpers_distinguish_exact_and_compound_cfg_test() {
    let exact: syn::ItemMod = syn::parse_quote!(
        #[cfg(test)]
        mod tests;
    );
    assert!(has_exact_cfg_test_attr(&exact.attrs));
    assert!(cfg_mentions_test(&exact.attrs));

    let compound: syn::ItemMod = syn::parse_quote!(
        #[cfg(any(test, feature = "test-support"))]
        pub mod test_support;
    );
    assert!(!has_exact_cfg_test_attr(&compound.attrs));
    assert!(cfg_mentions_test(&compound.attrs));

    let feature_only: syn::ItemMod = syn::parse_quote!(
        #[cfg(feature = "desktop")]
        pub mod desktop;
    );
    assert!(!has_exact_cfg_test_attr(&feature_only.attrs));
    assert!(!cfg_mentions_test(&feature_only.attrs));
}
