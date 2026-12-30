use std::fs;
use std::path::Path;

use super::{check_backend_root_layout, REQUIRED_KERNEL_MODULES};
use crate::workspace::WorkspaceSnapshot;

fn write_valid_kernel_layout(root: &Path) {
    let src = root.join("backend/asset_core/src");
    for dir in REQUIRED_KERNEL_MODULES {
        fs::create_dir_all(src.join(dir)).expect("mkdir");
    }
    let lib_rs = REQUIRED_KERNEL_MODULES
        .iter()
        .map(|name| format!("pub mod {name};\n"))
        .collect::<String>();
    fs::write(src.join("lib.rs"), lib_rs).expect("write lib.rs");
}

#[test]
fn real_repository_satisfies_backend_root_layout() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_backend_root_layout(&snapshot);
    assert!(
        report.violations.is_empty(),
        "unexpected backend_root_layout violations: {:?}",
        report.violations
    );
}

#[test]
fn valid_kernel_layout_passes() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_valid_kernel_layout(temp.path());
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_backend_root_layout(&snapshot);
    assert!(report.violations.is_empty(), "{:?}", report.violations);
}

#[test]
fn rejects_legacy_four_layer_module_and_dir() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_valid_kernel_layout(temp.path());
    fs::create_dir_all(temp.path().join("backend/asset_core/src/application")).unwrap();
    let lib = temp.path().join("backend/asset_core/src/lib.rs");
    let mut content = fs::read_to_string(&lib).unwrap();
    content.push_str("pub mod application;\n");
    fs::write(&lib, content).unwrap();

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_backend_root_layout(&snapshot);
    assert_eq!(report.violations.len(), 2, "{:?}", report.violations);
}

#[test]
fn rejects_stray_root_directory() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_valid_kernel_layout(temp.path());
    fs::create_dir_all(temp.path().join("backend/asset_core/src/legacy")).unwrap();

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_backend_root_layout(&snapshot);
    assert_eq!(report.violations.len(), 1);
    assert!(report.violations[0].message.contains("legacy"));
}

#[test]
fn rejects_unexpected_root_module() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_valid_kernel_layout(temp.path());
    let lib = temp.path().join("backend/asset_core/src/lib.rs");
    let mut content = fs::read_to_string(&lib).unwrap();
    content.push_str("pub mod legacy;\n");
    fs::write(&lib, content).unwrap();

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_backend_root_layout(&snapshot);
    assert_eq!(report.violations.len(), 1);
    assert!(report.violations[0].message.contains("unexpected"));
}

#[test]
fn rejects_backend_self_alias_and_reexport_alias() {
    for alias_stmt in [
        "pub use self as backend;\n",
        "pub use asset_core as backend;\n",
        "pub use {self as backend};\n",
    ] {
        let temp = tempfile::tempdir().expect("tempdir");
        write_valid_kernel_layout(temp.path());
        let lib = temp.path().join("backend/asset_core/src/lib.rs");
        let mut content = fs::read_to_string(&lib).unwrap();
        content.push_str(alias_stmt);
        fs::write(&lib, content).unwrap();

        let snapshot = WorkspaceSnapshot::load(temp.path());
        let report = check_backend_root_layout(&snapshot);
        assert_eq!(
            report.violations.len(),
            1,
            "expected violation for `{alias_stmt}`, got {:?}",
            report.violations
        );
        assert!(report.violations[0].message.contains("backend"));
    }
}

#[test]
fn rejects_cfg_test_gated_kernel_module() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_valid_kernel_layout(temp.path());
    let lib = temp.path().join("backend/asset_core/src/lib.rs");
    let content = fs::read_to_string(&lib)
        .unwrap()
        .replace("pub mod db;\n", "#[cfg(test)]\npub mod db;\n");
    fs::write(&lib, content).unwrap();

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_backend_root_layout(&snapshot);
    assert_eq!(report.violations.len(), 1, "{:?}", report.violations);
    assert!(report.violations[0].message.contains("cfg(test)"));
}
