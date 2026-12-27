use std::fs;
use std::path::PathBuf;

use super::*;
use crate::adapters::runner::snapshot_conversation_adapter_package;
use uuid::Uuid;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aiw-diff-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create fixture root");
        Self(root)
    }

    fn write(&self, relative: &str, bytes: &str) {
        let path = self.0.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(path, bytes).expect("write fixture file");
    }

    fn remove(&self, relative: &str) {
        fs::remove_file(self.0.join(relative)).expect("remove fixture file");
    }

    fn manifest(&self) -> PackageFileManifest {
        snapshot_conversation_adapter_package(&self.0)
            .expect("snapshot fixture")
            .manifest
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn identical_trees_produce_an_empty_diff() {
    let fixture = Fixture::new();
    fixture.write("adapter.sh", "#!/bin/sh\n");
    fixture.write("nested/helper.mjs", "export default 1;\n");
    let manifest = fixture.manifest();

    let diff = diff_package_manifests(&manifest, &manifest);

    assert!(diff.identical);
    assert!(diff.is_empty());
    assert_eq!(diff.change_count(), 0);
    assert_eq!(diff.summary_lines(), "");
}

#[test]
fn diff_reports_added_modified_and_removed_files_with_byte_deltas() {
    let fixture = Fixture::new();
    fixture.write("adapter.sh", "#!/bin/sh\n");
    fixture.write("old.mjs", "keep\n");
    fixture.write("payload-policy.mjs", "v1\n");
    let before = fixture.manifest();

    fixture.write("adapter.sh", "#!/bin/sh\necho hi\n");
    fixture.remove("old.mjs");
    fixture.write("new.mjs", "brand new\n");
    fixture.write("payload-policy.mjs", "v2\n");
    let after = fixture.manifest();

    let diff = diff_package_manifests(&before, &after);

    assert!(!diff.identical);
    assert_eq!(diff.added_count, 1);
    assert_eq!(diff.modified_count, 2);
    assert_eq!(diff.removed_count, 1);
    assert_eq!(diff.added[0].path, "new.mjs");
    assert_eq!(diff.added[0].bytes, Some(10));
    assert_eq!(diff.added[0].delta_bytes, 10);
    assert_eq!(diff.removed[0].path, "old.mjs");
    assert_eq!(diff.removed[0].previous_bytes, Some(5));
    assert_eq!(diff.removed[0].delta_bytes, -5);

    let modified_paths = diff
        .modified
        .iter()
        .map(|change| change.path.as_str())
        .collect::<Vec<_>>();
    assert_eq!(modified_paths, vec!["adapter.sh", "payload-policy.mjs"]);
    let adapter_change = &diff.modified[0];
    assert_eq!(
        adapter_change.delta_bytes, 8,
        "字节差值必须是新旧大小之差：10 B -> 18 B"
    );
    assert_eq!(adapter_change.previous_bytes, Some(10));
    assert_eq!(adapter_change.bytes, Some(18));

    let summary = diff.summary_lines();
    assert!(summary.contains("+ new.mjs (10 B)"), "summary: {summary}");
    assert!(
        summary.contains("- old.mjs (was 5 B)"),
        "summary: {summary}"
    );
    assert!(
        summary.contains("~ adapter.sh (10 B -> 18 B, +8 B)"),
        "summary: {summary}"
    );
}

#[test]
fn package_files_are_never_tagged_as_legacy_common_overlay() {
    let fixture = Fixture::new();
    fixture.write("payload-policy.mjs", "v1\n");
    fixture.write("driver.mjs", "export function probe() {}\n");
    let before = fixture.manifest();
    fixture.write("payload-policy.mjs", "v2\n");
    fixture.write("driver.mjs", "export function probe() { return {}; }\n");
    let after = fixture.manifest();

    let diff = diff_package_manifests(&before, &after);

    let policy = diff
        .modified
        .iter()
        .find(|change| change.path == "payload-policy.mjs")
        .expect("policy file change");
    assert!(
        !policy.via_common,
        "legacy common/ overlay is retired under ADR-0030"
    );
    let own = diff
        .modified
        .iter()
        .find(|change| change.path == "driver.mjs")
        .expect("driver change");
    assert!(!own.via_common);
}

#[test]
fn diff_summaries_truncate_at_the_display_limit() {
    let fixture = Fixture::new();
    let before = fixture.manifest();
    for index in 0..(PACKAGE_FILE_DIFF_SUMMARY_LIMIT + 3) {
        fixture.write(&format!("file-{index:02}.txt"), "x\n");
    }
    let after = fixture.manifest();

    let diff = diff_package_manifests(&before, &after);

    assert_eq!(diff.added_count, PACKAGE_FILE_DIFF_SUMMARY_LIMIT + 3);
    assert_eq!(diff.added.len(), PACKAGE_FILE_DIFF_SUMMARY_LIMIT);
    assert_eq!(diff.overflow_count, 3);
    assert!(diff.truncated);
    assert!(
        diff.summary_lines().contains("... 3 more changed files"),
        "summary must report the overflow count: {}",
        diff.summary_lines()
    );
}

#[test]
fn diff_package_dirs_compares_an_absent_previous_snapshot_as_all_added() {
    let fixture = Fixture::new();
    fixture.write("adapter.sh", "#!/bin/sh\n");

    let diff = diff_package_dirs(None, &fixture.0).expect("diff directory");

    assert_eq!(diff.added_count, 1);
    assert_eq!(diff.added[0].path, "adapter.sh");
    assert_eq!(diff.added[0].delta_bytes, 10);
    assert_eq!(diff.removed_count, 0);
}

#[test]
fn package_file_diff_serializes_to_the_documented_shape() {
    let fixture = Fixture::new();
    let before = fixture.manifest();
    fixture.write("adapter.sh", "#!/bin/sh\n");
    let after = fixture.manifest();

    let diff = diff_package_manifests(&before, &after);
    let value = serde_json::to_value(&diff).expect("serialize diff");

    assert_eq!(value["added_count"], 1);
    assert_eq!(value["modified_count"], 0);
    assert_eq!(value["removed_count"], 0);
    assert_eq!(value["identical"], false);
    assert_eq!(value["truncated"], false);
    assert_eq!(value["summary_limit"], PACKAGE_FILE_DIFF_SUMMARY_LIMIT);
    assert_eq!(value["added"][0]["path"], "adapter.sh");
    assert_eq!(value["added"][0]["delta_bytes"], 10);
    assert!(value["added"][0].get("previous_bytes").is_none());
}
