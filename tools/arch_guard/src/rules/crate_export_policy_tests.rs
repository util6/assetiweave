use std::fs;
use std::path::Path;

use super::{
    check_crate_export_policy, check_crate_export_policy_in_snapshot, LEGACY_PRELUDE_ALLOWLIST,
};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_satisfies_crate_export_policy() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_crate_export_policy(&snapshot);
    assert!(
        report.violations.is_empty(),
        "unexpected crate export policy violations: {:?}",
        report.violations
    );
    assert!(LEGACY_PRELUDE_ALLOWLIST.is_empty());
}

#[test]
fn rejects_slice_public_submodules_wildcard_reexports_and_new_prelude_rs() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/accounts/src/lib.rs",
        "pub mod store;\nmod service;\npub use service::AccountsService;\n",
    );
    write_file(
        temp.path(),
        "backend/asset_service/src/agents/mod.rs",
        "pub use asset_core::contracts::agents::*;\n",
    );
    write_file(
        temp.path(),
        "backend/asset_service/src/lib.rs",
        "pub mod delegates;\npub mod skills {\n    pub use ::skills::Skill;\n}\n",
    );
    write_file(
        temp.path(),
        "backend/accounts/src/prelude.rs",
        "pub use crate::store::*;\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);

    assert!(report.violations.iter().any(|v| {
        v.rule == "no-public-slice-submodule" && v.file == "backend/accounts/src/lib.rs"
    }));
    assert!(report.violations.iter().any(|v| {
        v.rule == "no-root-wildcard-reexport" && v.file == "backend/asset_service/src/agents/mod.rs"
    }));
    assert!(report.violations.iter().any(|v| {
        v.rule == "no-public-slice-submodule" && v.file == "backend/asset_service/src/lib.rs"
    }));
    assert!(report.violations.iter().any(|v| {
        v.rule == "no-new-prelude-file" && v.file == "backend/accounts/src/prelude.rs"
    }));
}

#[test]
fn rejects_nested_and_restricted_wildcard_reexports() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/skills/src/lib.rs",
        "pub use crate::catalog::{Item, *};\npub(crate) use crate::other::*;\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);
    let wildcards: Vec<_> = report
        .violations
        .iter()
        .filter(|v| v.rule == "no-root-wildcard-reexport")
        .collect();
    assert_eq!(wildcards.len(), 2, "violations: {:?}", report.violations);
    assert_eq!(wildcards[0].line, 1);
    assert_eq!(wildcards[1].line, 2);
}

#[test]
fn allows_cfg_gated_test_support_in_slice_crate_root() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/conversations/src/lib.rs",
        "mod domain;\n#[cfg(any(test, feature = \"test-support\"))]\npub mod test_support;\npub use domain::Id;\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);
    assert!(
        report.violations.is_empty(),
        "unexpected violations: {:?}",
        report.violations
    );
}

#[test]
fn rejects_ungated_test_support_in_slice_crate_root() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/conversations/src/lib.rs",
        "#[cfg(feature = \"test-support\")]\npub mod test_support;\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);
    assert!(report.violations.iter().any(|v| {
        v.rule == "no-public-slice-submodule" && v.file == "backend/conversations/src/lib.rs"
    }));
}

#[test]
fn rejects_rebuilding_horizontal_layer_dirs_in_slice_crates() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/skills/src/domain/mod.rs",
        "pub struct Skill;\n",
    );
    write_file(
        temp.path(),
        "backend/memory/src/service/mod.rs",
        "pub struct Memory;\n",
    );
    write_file(
        temp.path(),
        "backend/conversations/src/search/infra/engine.rs",
        "pub struct Engine;\n",
    );
    write_file(
        temp.path(),
        "backend/skills/src/tests/domain/mod.rs",
        "pub struct Fixture;\n",
    );
    write_file(
        temp.path(),
        "backend/accounts/src/store.rs",
        "pub struct Account;\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);
    let mut dir_violations: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "no-horizontal-layer-dirs")
        .map(|v| v.file.as_str())
        .collect();
    dir_violations.sort();
    assert_eq!(
        dir_violations,
        vec![
            "backend/conversations/src/search/infra",
            "backend/memory/src/service",
            "backend/skills/src/domain",
            "backend/skills/src/tests/domain",
        ]
    );
}

#[test]
fn allows_single_file_service_store_modules_and_capability_dirs() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/skills/src/lib.rs",
        "mod catalog;\nmod service;\n#[cfg(any(test, feature = \"test-support\"))]\npub mod test_support;\n",
    );
    write_file(
        temp.path(),
        "backend/skills/src/service.rs",
        "pub struct SkillsService;\n",
    );
    write_file(
        temp.path(),
        "backend/skills/src/catalog/model.rs",
        "pub struct Skill;\n",
    );
    write_file(
        temp.path(),
        "backend/accounts/src/store.rs",
        "pub struct Account;\n",
    );
    write_file(
        temp.path(),
        "backend/conversations/src/storage/three_tier/mod.rs",
        "pub struct Tier;\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);
    assert!(
        report.violations.is_empty(),
        "unexpected violations: {:?}",
        report.violations
    );
}

#[test]
fn rejects_agent_engine_and_agent_providers_pub_mod_layer_dirs_and_reserved_mod_names() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/agent_engine/src/lib.rs",
        "pub mod core;\npub mod drivers;\n",
    );
    write_file(
        temp.path(),
        "backend/agent_providers/src/lib.rs",
        "pub mod service;\n",
    );
    write_file(
        temp.path(),
        "backend/agent_engine/src/application/mod.rs",
        "",
    );
    write_file(
        temp.path(),
        "backend/agent_engine/src/infrastructure/mod.rs",
        "",
    );
    write_file(
        temp.path(),
        "desktop/src/main.rs",
        "mod test;\nfn main() {}\n",
    );

    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(&snapshot, &[], false);

    assert!(report.violations.iter().any(|v| {
        v.rule == "no-public-slice-submodule" && v.file == "backend/agent_engine/src/lib.rs"
    }));
    assert!(report.violations.iter().any(|v| {
        v.rule == "no-public-slice-submodule" && v.file == "backend/agent_providers/src/lib.rs"
    }));
    let mut dirs: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "no-horizontal-layer-dirs")
        .map(|v| v.file.as_str())
        .collect();
    dirs.sort();
    assert_eq!(
        dirs,
        vec![
            "backend/agent_engine/src/application",
            "backend/agent_engine/src/infrastructure",
        ]
    );
    let mut reserved: Vec<&str> = report
        .violations
        .iter()
        .filter(|v| v.rule == "no-reserved-top-level-module")
        .map(|v| v.file.as_str())
        .collect();
    reserved.sort();
    assert_eq!(
        reserved,
        vec!["backend/agent_engine/src/lib.rs", "desktop/src/main.rs"]
    );
}

#[test]
fn detects_stale_prelude_allowlist_entry() {
    let temp = tempfile::tempdir().expect("tempdir");
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_crate_export_policy_in_snapshot(
        &snapshot,
        &["backend/skills/src/old/prelude.rs"],
        true,
    );
    assert_eq!(report.violations.len(), 1);
    assert_eq!(report.violations[0].rule, "stale-prelude-allowlist");
}
