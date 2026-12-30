use std::fs;
use std::path::Path;

use super::check_pure_mod_rs_with_allowlists;

fn write_mod_rs(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn pure_barrel_mod_rs_passes() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_mod_rs(
        temp.path(),
        "backend/demo/src/cap/mod.rs",
        r#"//! Pure barrel module.

#[macro_use]
mod macros;
mod handler;
pub mod schema;
pub(crate) mod support;

pub use handler::run;
pub(crate) use support::helper;
pub(super) use schema::Input;

#[cfg(test)]
#[path = "cap_tests.rs"]
mod tests;
"#,
    );

    let report = check_pure_mod_rs_with_allowlists(temp.path(), &[], &[], true);
    assert!(
        report.violations.is_empty(),
        "expected no violations, got: {:?}",
        report.violations
    );
    assert_eq!(report.scanned_files, 1);
}

#[test]
fn detects_disallowed_items_with_exact_lines() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_mod_rs(
        temp.path(),
        "backend/demo/src/cap/mod.rs",
        r#"mod child;
pub fn leaked_pub() {}
pub(super) fn leaked_super() {}
pub struct BadStruct;
impl BadStruct {}
pub const BAD_CONST: u32 = 1;
pub static BAD_STATIC: u32 = 2;
macro_rules! bad_macro { () => {}; }
mod inline_mod {}
"#,
    );

    let report = check_pure_mod_rs_with_allowlists(temp.path(), &[], &[], true);
    let summary: Vec<(&str, usize)> = report.violations.iter().map(|v| (v.rule, v.line)).collect();
    assert_eq!(
        summary,
        vec![
            ("no-item-in-mod-rs", 2),
            ("no-item-in-mod-rs", 3),
            ("no-item-in-mod-rs", 4),
            ("no-item-in-mod-rs", 5),
            ("no-item-in-mod-rs", 6),
            ("no-item-in-mod-rs", 7),
            ("no-item-in-mod-rs", 8),
            ("no-item-in-mod-rs", 9),
        ],
        "violations: {:?}",
        report.violations
    );
}

#[test]
fn detects_private_use_conveyor_belt() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_mod_rs(
        temp.path(),
        "backend/demo/src/repo/mod.rs",
        r#"use std::collections::BTreeMap;
mod queries;
pub use queries::load;
"#,
    );

    let report = check_pure_mod_rs_with_allowlists(temp.path(), &[], &[], true);
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].rule, "no-private-use-in-mod-rs");
    assert_eq!(report.violations[0].line, 1);
}

#[test]
fn allowlisted_legacy_files_pass_and_cleaned_entries_fail_stale() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_mod_rs(
        temp.path(),
        "backend/demo/src/legacy/mod.rs",
        "pub fn old_fn() {}\n",
    );
    write_mod_rs(
        temp.path(),
        "backend/demo/src/cleaned/mod.rs",
        "mod inner;\npub use inner::run;\n",
    );
    write_mod_rs(
        temp.path(),
        "backend/demo/src/repo/mod.rs",
        "use std::fmt;\nmod queries;\n",
    );

    let report = check_pure_mod_rs_with_allowlists(
        temp.path(),
        &[
            "backend/demo/src/legacy/mod.rs",
            "backend/demo/src/cleaned/mod.rs",
            "backend/demo/src/missing/mod.rs",
        ],
        &[
            "backend/demo/src/repo/mod.rs",
            "backend/demo/src/legacy/mod.rs",
        ],
        true,
    );

    let rules_and_files: Vec<(&str, &str)> = report
        .violations
        .iter()
        .map(|v| (v.rule, v.file.as_str()))
        .collect();
    assert_eq!(
        rules_and_files,
        vec![
            ("stale-mod-rs-allowlist", "backend/demo/src/cleaned/mod.rs"),
            ("stale-mod-rs-allowlist", "backend/demo/src/missing/mod.rs"),
            (
                "stale-private-use-allowlist",
                "backend/demo/src/legacy/mod.rs"
            ),
        ],
        "violations: {:?}",
        report.violations
    );
}
