use std::fs;
use std::path::Path;

use super::{check_no_async_blocking_fs, scan_async_blocking_fs_in_ast};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_passes_no_async_blocking_fs() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_no_async_blocking_fs(&snapshot);
    assert!(report.scanned_files > 0);
    assert!(
        report.violations.is_empty(),
        "unexpected no_async_blocking_fs violations: {:?}",
        report.violations
    );
}

#[test]
fn rejects_pre_fix_inline_resolve_real_path_lossy_in_async_fn() {
    let sample = r#"
impl SkillsService {
    pub(crate) async fn load_tracked_skill_catalog_snapshot(&self) -> AppResult<()> {
        for row in skill_rows {
            let stored_path: String = row.try_get("stored_path")?;
            let resolved_real_path = resolve_real_path_lossy(&stored_path).canonical_path;
            let _ = resolved_real_path;
        }
        Ok(())
    }
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_async_blocking_fs_in_ast(&ast, "backend/skills/src/ports.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
    assert_eq!(violations[0].rule, "async-blocking-fs");
    assert!(violations[0].message.contains("resolve_real_path_lossy"));
}

#[test]
fn rejects_resolve_skill_invocation_std_fs_and_fs_canonicalize_in_async_fn_or_block() {
    let sample = r#"
pub async fn prepare_plan() {
    let attribution = index.resolve_skill_invocation(&fact);
    let _ = std::fs::canonicalize("/tmp/skill");
    let _ = attribution;
}

pub fn make_future() -> impl Future<Output = ()> {
    async move {
        let _ = fs::canonicalize("/tmp/other");
    }
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_async_blocking_fs_in_ast(
        &ast,
        "backend/conversations/src/records/skill_invocations_query.rs",
    );
    assert_eq!(violations.len(), 3, "violations: {:?}", violations);
}

#[test]
fn rejects_eager_blocking_arg_evaluated_before_spawn_blocking_closure() {
    let sample = r#"
pub async fn sneaky() {
    let _ = tokio::task::spawn_blocking({
        let p = std::fs::canonicalize("/tmp/eager").unwrap();
        move || p
    }).await;
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_async_blocking_fs_in_ast(&ast, "backend/skills/src/ports.rs");
    assert_eq!(violations.len(), 1, "violations: {:?}", violations);
    assert!(violations[0].message.contains("std::fs::canonicalize"));
}

#[test]
fn allows_spawn_blocking_closures_tokio_fs_sync_helpers_cfg_test_and_comments() {
    let sample = r#"
impl TrackedSkillCatalogIndex {
    pub fn resolve_skill_invocation(&self, fact: &SkillInvocationFact) -> () {
        let _ = resolve_real_path_lossy("x");
    }
}

pub async fn load_snapshot() {
    // std::fs::canonicalize("/tmp/comment")
    let _s = "resolve_real_path_lossy(\"/tmp/str\")";
    let _async_ok = tokio::fs::canonicalize("/tmp/async-ok").await;
    let _async_abs = ::tokio::fs::canonicalize("/tmp/async-abs").await;
    let _resolved = tokio::task::spawn_blocking(move || {
        let _a = resolve_real_path_lossy("/tmp/a");
        std::fs::canonicalize("/tmp/b").ok()
    }).await;
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn helper_test() {
        let _ = resolve_real_path_lossy("/tmp/test");
    }
}
"#;
    let ast = syn::parse_file(sample).expect("parse");
    let violations = scan_async_blocking_fs_in_ast(&ast, "backend/skills/src/ports.rs");
    assert!(violations.is_empty(), "violations: {:?}", violations);
}

#[test]
fn respects_exact_target_scopes_and_ignores_test_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/other/src/file.rs",
        "pub async fn ok() { let _ = fs::canonicalize(\"/tmp\"); }\n",
    );
    write_file(
        temp.path(),
        "backend/conversations/src/records/foo_tests.rs",
        "pub async fn ok() { let _ = fs::canonicalize(\"/tmp\"); }\n",
    );
    write_file(
        temp.path(),
        "backend/conversations/src/storage/bad.rs",
        "pub async fn bad() { let _ = std::fs::canonicalize(\"/tmp\"); }\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_no_async_blocking_fs(&snapshot);
    assert_eq!(report.scanned_files, 1);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(
        report.violations[0].file,
        "backend/conversations/src/storage/bad.rs"
    );
}
