use std::fs;
use std::path::Path;

use super::{check_host_fs_guard, scan_host_fs_guard_in_ast};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_passes_host_and_mounting_fs_guard() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_host_fs_guard(&snapshot);
    assert!(report.scanned_files > 0);
    assert!(
        report.violations.is_empty(),
        "unexpected host_fs_guard violations: {:?}",
        report.violations
    );
}

#[test]
fn rejects_unguarded_cli_policy_key_mutating_home_dir() {
    let sample = r#"
pub fn load_or_create_cli_policy_key(home_dir: &Path) -> InfraResult<[u8; 32]> {
    let dir = home_dir.join(".runtime");
    fs::create_dir_all(&dir)?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    Ok([0u8; 32])
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations =
        scan_host_fs_guard_in_ast(&ast, "backend/asset_core/src/host/cli_policy_key.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
    assert_eq!(violations[0].rule, "host-fs-mutation-guard");
    assert!(violations[0]
        .message
        .contains("ensure_test_filesystem_mutation_isolated"));
    assert!(violations[0].message.contains("found 2"));
}

#[test]
fn allows_guarded_mutations_read_only_files_and_cfg_test_mutations() {
    let guarded = r#"
pub fn write_key(home_dir: &Path) -> InfraResult<()> {
    crate::runtime::config::ensure_test_filesystem_mutation_isolated(home_dir, "create")?;
    fs::create_dir_all(home_dir)?;
    Ok(())
}
"#;
    let ast = syn::parse_file(guarded).expect("parse");
    assert!(
        scan_host_fs_guard_in_ast(&ast, "backend/asset_core/src/host/cli_policy_key.rs").is_empty()
    );

    let read_only_and_test = r#"
pub fn read_key(path: &Path) -> std::io::Result<Vec<u8>> {
    // fs::write(path, b"comment")
    let _ = "fs::remove_file(path)";
    fs::read(path)
}

#[cfg(test)]
mod tests {
    fn setup(path: &Path) {
        let _ = fs::create_dir_all(path);
        let _ = std::fs::File::create(path.join("x"));
    }
}
"#;
    let ast = syn::parse_file(read_only_and_test).expect("parse");
    assert!(scan_host_fs_guard_in_ast(&ast, "backend/asset_core/src/host/reader.rs").is_empty());
}

#[test]
fn ignores_guard_mention_only_in_comment_or_string() {
    let sample = r#"
pub fn bad_write(path: &Path) -> std::io::Result<()> {
    // ensure_test_filesystem_mutation_isolated(path, "write")
    let _ = "ensure_test_filesystem_mutation_isolated(path, \"write\")";
    std::fs::write(path, b"hi")
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_host_fs_guard_in_ast(&ast, "backend/skills/src/mounting/writer.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
}

#[test]
fn snapshot_scans_only_host_and_mounting_production_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/other/src/writer.rs",
        "pub fn w(p: &Path) { let _ = fs::write(p, b\"x\"); }\n",
    );
    write_file(
        temp.path(),
        "backend/skills/src/mounting/mounts_test_support.rs",
        "pub fn w(p: &Path) { let _ = fs::write(p, b\"x\"); }\n",
    );
    write_file(
        temp.path(),
        "backend/skills/src/mounting/driver.rs",
        "pub fn w(p: &Path) { let _ = File::create(p); }\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_host_fs_guard(&snapshot);
    assert_eq!(report.scanned_files, 1);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(
        report.violations[0].file,
        "backend/skills/src/mounting/driver.rs"
    );
}
