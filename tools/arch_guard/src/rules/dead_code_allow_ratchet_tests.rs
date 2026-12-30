use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use tempfile::TempDir;

use super::{
    check_dead_code_allow_ratchet, check_dead_code_allow_ratchet_in_snapshot, format_baseline_json,
    parse_baseline_json, update_dead_code_baseline, BASELINE_REL_PATH,
};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

#[test]
fn rejects_new_allow_dead_code_in_unlisted_file() {
    let temp = TempDir::new().unwrap();
    write_file(
        temp.path(),
        "backend/skills/src/lib.rs",
        r#"
#[allow(dead_code)]
fn legacy_unused() {}

#[cfg(test)]
mod tests {
    #[allow(dead_code)]
    fn ignored_in_cfg_test() {}
}
"#,
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_dead_code_allow_ratchet_in_snapshot(&snapshot, &BTreeMap::new());
    assert_eq!(
        report.violations.len(),
        1,
        "violations: {:?}",
        report.violations
    );
    assert_eq!(report.violations[0].rule, "no-new-allow-dead-code");
    assert_eq!(report.violations[0].file, "backend/skills/src/lib.rs");
    assert_eq!(report.violations[0].line, 2);
}

#[test]
fn rejects_count_increase_and_catches_inner_and_cfg_attr_variants() {
    let temp = TempDir::new().unwrap();
    write_file(
        temp.path(),
        "backend/skills/src/legacy.rs",
        r#"
#![allow(dead_code, unused_imports)]

#[cfg_attr(windows, allow(dead_code))]
const FOO: &str = "a";

#[allow(dead_code)]
struct Bar;
"#,
    );
    let mut baseline = BTreeMap::new();
    baseline.insert("backend/skills/src/legacy.rs".to_string(), 2);

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_dead_code_allow_ratchet_in_snapshot(&snapshot, &baseline);
    assert_eq!(
        report.violations.len(),
        1,
        "violations: {:?}",
        report.violations
    );
    assert_eq!(report.violations[0].rule, "allow-dead-code-increased");
    assert!(report.violations[0].message.contains("2 to 3"));
}

#[test]
fn reports_stale_baseline_when_count_decreases_or_file_is_removed() {
    let temp = TempDir::new().unwrap();
    write_file(
        temp.path(),
        "backend/skills/src/legacy.rs",
        "#[allow(dead_code)]\nfn still_here() {}\n",
    );
    let mut baseline = BTreeMap::new();
    baseline.insert("backend/skills/src/legacy.rs".to_string(), 2);
    baseline.insert("backend/skills/src/deleted.rs".to_string(), 1);

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_dead_code_allow_ratchet_in_snapshot(&snapshot, &baseline);
    assert_eq!(
        report.violations.len(),
        2,
        "violations: {:?}",
        report.violations
    );
    assert!(report
        .violations
        .iter()
        .all(|v| v.rule == "stale-dead-code-baseline"));
}

#[test]
fn update_baseline_only_shrinks_and_refuses_growth() {
    let temp = TempDir::new().unwrap();
    write_file(
        temp.path(),
        "backend/skills/src/legacy.rs",
        "#[allow(dead_code)]\nfn one() {}\n",
    );
    let mut baseline = BTreeMap::new();
    baseline.insert("backend/skills/src/legacy.rs".to_string(), 3);
    baseline.insert("backend/skills/src/removed.rs".to_string(), 1);
    write_file(
        temp.path(),
        BASELINE_REL_PATH,
        &format_baseline_json(&baseline),
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let (old_total, new_total) = update_dead_code_baseline(&snapshot).unwrap();
    assert_eq!((old_total, new_total), (4, 1));
    let updated_raw = fs::read_to_string(temp.path().join(BASELINE_REL_PATH)).unwrap();
    let updated = parse_baseline_json(&updated_raw).unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(updated.get("backend/skills/src/legacy.rs"), Some(&1));

    // Now grow count and verify update refuses.
    write_file(
        temp.path(),
        "backend/skills/src/legacy.rs",
        "#[allow(dead_code)]\nfn one() {}\n#[allow(dead_code)]\nfn two() {}\n",
    );
    let grown_snapshot = WorkspaceSnapshot::load(temp.path());
    let err = update_dead_code_baseline(&grown_snapshot).unwrap_err();
    assert!(err.contains("shrink-only"), "unexpected error: {err}");
}

#[test]
fn ignores_test_only_files_and_comments_and_strings() {
    let temp = TempDir::new().unwrap();
    write_file(
        temp.path(),
        "backend/skills/src/lib.rs",
        r##"
// #[allow(dead_code)]
const DOC: &str = "#[allow(dead_code)]";
#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
"##,
    );
    write_file(
        temp.path(),
        "backend/skills/src/lib_tests.rs",
        "#[allow(dead_code)]\nfn helper() {}\n",
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_dead_code_allow_ratchet_in_snapshot(&snapshot, &BTreeMap::new());
    assert!(
        report.violations.is_empty(),
        "violations: {:?}",
        report.violations
    );
}

#[test]
fn real_repository_matches_dead_code_allow_baseline() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_dead_code_allow_ratchet(&snapshot);
    assert!(
        report.violations.is_empty(),
        "unexpected dead_code allow ratchet violations:\n{}",
        report
            .violations
            .iter()
            .map(|v| format!("  {v}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}
