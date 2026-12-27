use super::*;
use tempfile::TempDir;

#[test]
fn cleaning_bundle_includes_all_eight_passes_and_core_modules() {
    let names: Vec<&str> = BUNDLED_CLEANING_CORE_FILES
        .iter()
        .map(|(rel, _)| *rel)
        .collect();
    for expected in [
        "cleaning-package.json",
        "pipeline.mjs",
        "reproject.mjs",
        "shell-projector.mjs",
        "passes/01-turn-continuation.mjs",
        "passes/02-prune-empty-turns.mjs",
        "passes/03-terminal-text.mjs",
        "passes/04-execution-and-diff.mjs",
        "passes/05-ambient-and-reasoning.mjs",
        "passes/06-skill-mentions.mjs",
        "passes/07-text-budget.mjs",
        "passes/08-subagent-indices.mjs",
        "protocol-frames/index.mjs",
        "protocol-frames/frame-classifier.mjs",
        "shared/continuation-policy.mjs",
        "shared/turn-continuation-rules.json",
    ] {
        assert!(
            names.contains(&expected),
            "missing bundled cleaning file: {expected}"
        );
    }
}

#[test]
fn cleaning_materialization_preserves_existing_edits_and_digest_tracks_subfiles() {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&root).expect("materialize cleaning");

    let disk_digest = cleaning_core_content_digest(&root).expect("disk digest");
    assert_eq!(disk_digest, bundled_cleaning_core_content_digest());

    // Modify a nested pass file (07-text-budget.mjs) and verify digest changes.
    let budget_path = root.join("passes/07-text-budget.mjs");
    let original = fs::read_to_string(&budget_path).expect("read budget pass");
    fs::write(&budget_path, format!("{original}\n// user-override\n")).expect("write override");

    let updated_digest = cleaning_core_content_digest(&root).expect("updated digest");
    assert_ne!(updated_digest, disk_digest);

    // Re-materializing must NOT overwrite the user edit.
    materialize_cleaning_runtime_scripts_at(&root).expect("re-materialize");
    let after = fs::read_to_string(&budget_path).expect("read budget pass after");
    assert!(after.contains("// user-override"));
}

#[test]
fn cleaning_continuation_override_loader_handles_missing_invalid_and_valid() {
    let dir = TempDir::new().expect("temp dir");
    assert!(load_continuation_rules_override_from_home(dir.path()).is_none());

    let rules_dir = dir.path().join("adapter-rules");
    fs::create_dir_all(&rules_dir).unwrap();
    let rules_path = rules_dir.join("turn-continuation.json");

    fs::write(&rules_path, "{invalid json").unwrap();
    assert!(load_continuation_rules_override_from_home(dir.path()).is_none());

    fs::write(&rules_path, "[1, 2, 3]").unwrap();
    assert!(load_continuation_rules_override_from_home(dir.path()).is_none());

    fs::write(&rules_path, r#"{"max_prompt_chars": 96}"#).unwrap();
    let loaded = load_continuation_rules_override_from_home(dir.path()).expect("valid override");
    assert_eq!(loaded["max_prompt_chars"], 96);
}
