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
