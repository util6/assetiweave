use super::*;
use std::fs;
use uuid::Uuid;

#[test]
fn compose_runtime_hash_ignores_host_only_runners_and_tracks_shared_libraries() {
    let root = std::env::temp_dir().join(format!("aiw-content-digest-{}", Uuid::new_v4()));
    let adapter_dir = root.join("adapter");
    let common_dir = root.join("common");
    fs::create_dir_all(&adapter_dir).expect("create adapter dir");
    fs::create_dir_all(&common_dir).expect("create common dir");

    fs::write(common_dir.join("payload-policy.mjs"), "// policy v1\n").unwrap();
    fs::write(common_dir.join("shell-projector.cjs"), "// projector v1\n").unwrap();
    fs::write(common_dir.join("reproject-runner.mjs"), "// runner v1\n").unwrap();
    fs::write(
        common_dir.join("projector-adapter.cjs"),
        "// host adapter v1\n",
    )
    .unwrap();
    fs::write(common_dir.join("projector-manifest.json"), "{}\n").unwrap();

    let baseline = compose_runtime_hash("base-1", Some(&adapter_dir), Some(&common_dir))
        .expect("baseline hash");

    // Host-only runners/manifests must not alter adapter composite hash.
    fs::write(common_dir.join("reproject-runner.mjs"), "// runner v2\n").unwrap();
    fs::write(
        common_dir.join("projector-adapter.cjs"),
        "// host adapter v2\n",
    )
    .unwrap();
    fs::write(
        common_dir.join("projector-manifest.json"),
        "{\"version\":2}\n",
    )
    .unwrap();
    let after_host_runner_edit =
        compose_runtime_hash("base-1", Some(&adapter_dir), Some(&common_dir))
            .expect("after host runner edit");
    assert_eq!(after_host_runner_edit, baseline);

    // Shared runtime libraries still change the composite hash.
    fs::write(common_dir.join("payload-policy.mjs"), "// policy v2\n").unwrap();
    let after_policy_edit = compose_runtime_hash("base-1", Some(&adapter_dir), Some(&common_dir))
        .expect("after policy edit");
    assert_ne!(after_policy_edit, baseline);

    fs::write(common_dir.join("shell-projector.cjs"), "// projector v2\n").unwrap();
    let after_projector_edit =
        compose_runtime_hash("base-1", Some(&adapter_dir), Some(&common_dir))
            .expect("after projector edit");
    assert_ne!(after_projector_edit, after_policy_edit);

    fs::remove_dir_all(&root).ok();
}

#[test]
fn compose_embedded_runtime_hash_tracks_driver_tree_and_any_cleaning_subfile() {
    let root = std::env::temp_dir().join(format!("aiw-content-digest-emb-{}", Uuid::new_v4()));
    let driver_dir = root.join("driver");
    let cleaning_dir = root.join("cleaning");
    fs::create_dir_all(driver_dir.join("raw")).expect("create driver dir");
    crate::adapters::runner::embedded_js::materialize_cleaning_runtime_scripts_at(&cleaning_dir)
        .expect("materialize cleaning");

    fs::write(
        driver_dir.join("driver.mjs"),
        "export function probe() { return {}; }\n",
    )
    .unwrap();
    fs::write(driver_dir.join("raw/parts.mjs"), "export const v = 1;\n").unwrap();

    let baseline =
        compose_embedded_runtime_hash("base-emb", Some(&driver_dir), Some(&cleaning_dir))
            .expect("baseline hash");

    // Modifying a nested driver module changes the composite hash.
    fs::write(driver_dir.join("raw/parts.mjs"), "export const v = 2;\n").unwrap();
    let after_driver_edit =
        compose_embedded_runtime_hash("base-emb", Some(&driver_dir), Some(&cleaning_dir))
            .expect("after driver edit");
    assert_ne!(after_driver_edit, baseline);

    // Modifying ANY nested cleaning file (explicitly 07-text-budget.mjs) changes the composite hash.
    let budget_file = cleaning_dir.join("passes/07-text-budget.mjs");
    let orig_budget = fs::read_to_string(&budget_file).unwrap();
    fs::write(&budget_file, format!("{orig_budget}\n// tweaked\n")).unwrap();
    let after_cleaning_edit =
        compose_embedded_runtime_hash("base-emb", Some(&driver_dir), Some(&cleaning_dir))
            .expect("after cleaning edit");
    assert_ne!(after_cleaning_edit, after_driver_edit);

    fs::remove_dir_all(&root).ok();
}
