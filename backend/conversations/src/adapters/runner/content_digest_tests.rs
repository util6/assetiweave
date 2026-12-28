use super::*;
use std::fs;
use uuid::Uuid;

#[test]
fn compose_embedded_runtime_hash_tracks_driver_tree_and_any_cleaning_subfile() {
    let root = std::env::temp_dir().join(format!("aiw-content-digest-emb-{}", Uuid::new_v4()));
    let driver_dir = root.join("driver");
    let cleaning_dir = root.join("cleaning");
    fs::create_dir_all(driver_dir.join("storage")).expect("create driver dir");
    crate::adapters::runner::embedded_js::materialize_cleaning_runtime_scripts_at(&cleaning_dir)
        .expect("materialize cleaning");

    fs::write(
        driver_dir.join("driver.mjs"),
        "export function probe() { return {}; }\n",
    )
    .unwrap();
    fs::write(
        driver_dir.join("storage/parts.mjs"),
        "export const v = 1;\n",
    )
    .unwrap();

    let baseline =
        compose_embedded_runtime_hash("base-emb", Some(&driver_dir), Some(&cleaning_dir), &[])
            .expect("baseline hash");

    // Modifying a nested driver module changes the composite hash.
    fs::write(
        driver_dir.join("storage/parts.mjs"),
        "export const v = 2;\n",
    )
    .unwrap();
    let after_driver_edit =
        compose_embedded_runtime_hash("base-emb", Some(&driver_dir), Some(&cleaning_dir), &[])
            .expect("after driver edit");
    assert_ne!(after_driver_edit, baseline);

    // Modifying ANY nested cleaning file (explicitly text-budget.mjs) changes the composite hash.
    let budget_file = cleaning_dir.join("passes/text-budget.mjs");
    let orig_budget = fs::read_to_string(&budget_file).unwrap();
    fs::write(&budget_file, format!("{orig_budget}\n// tweaked\n")).unwrap();
    let after_cleaning_edit =
        compose_embedded_runtime_hash("base-emb", Some(&driver_dir), Some(&cleaning_dir), &[])
            .expect("after cleaning edit");
    assert_ne!(after_cleaning_edit, after_driver_edit);

    // Adding or modifying an active wrapper package changes the composite hash deterministically.
    let wrapper_dir = root.join("wrappers/t3code");
    fs::create_dir_all(&wrapper_dir).expect("create wrapper dir");
    fs::write(wrapper_dir.join("wrapper.mjs"), "export const v = 1;\n").unwrap();
    let with_wrapper_v1 = compose_embedded_runtime_hash(
        "base-emb",
        Some(&driver_dir),
        Some(&cleaning_dir),
        &[("t3code", &wrapper_dir)],
    )
    .expect("with wrapper v1");
    assert_ne!(with_wrapper_v1, after_cleaning_edit);

    fs::write(wrapper_dir.join("wrapper.mjs"), "export const v = 2;\n").unwrap();
    let with_wrapper_v2 = compose_embedded_runtime_hash(
        "base-emb",
        Some(&driver_dir),
        Some(&cleaning_dir),
        &[("t3code", &wrapper_dir)],
    )
    .expect("with wrapper v2");
    assert_ne!(with_wrapper_v2, with_wrapper_v1);

    // Ordering of wrapper slice must not affect the digest (sorted by wrapper id).
    let other_wrapper = root.join("wrappers/aionui");
    fs::create_dir_all(&other_wrapper).expect("create other wrapper");
    fs::write(other_wrapper.join("wrapper.mjs"), "export const v = 1;\n").unwrap();
    let order_a = compose_embedded_runtime_hash(
        "base-emb",
        Some(&driver_dir),
        Some(&cleaning_dir),
        &[("t3code", &wrapper_dir), ("aionui", &other_wrapper)],
    )
    .unwrap();
    let order_b = compose_embedded_runtime_hash(
        "base-emb",
        Some(&driver_dir),
        Some(&cleaning_dir),
        &[("aionui", &other_wrapper), ("t3code", &wrapper_dir)],
    )
    .unwrap();
    assert_eq!(order_a, order_b);

    fs::remove_dir_all(&root).ok();
}
