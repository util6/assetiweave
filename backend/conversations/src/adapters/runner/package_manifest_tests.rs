use super::*;
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use uuid::Uuid;

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("aiw-manifest-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("create fixture root");
        Self { root }
    }

    fn write(&self, relative: &str, bytes: &str) {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(path, bytes).expect("write fixture file");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// 金标值由独立于本实现的 shell 管道产出：
/// `printf '%s\0' 相对路径; cat 文件; printf '\0'` 按相对路径排序后整体 SHA-256。
const GOLDEN_HASH: &str = "a5b2205358628c7251fb9a03e3ef70423c52b75d94c9dfd38a2113d5dd72a297";
const GOLDEN_ALPHA_SHA256: &str =
    "8ed3f6ad685b959ead7022518e1af76cd816f8e8ec7ccdda1ed4018e8f2223f8";

fn golden_fixture() -> Fixture {
    let fixture = Fixture::new();
    fixture.write("a.txt", "alpha");
    fixture.write("nested/b.sh", "#!/bin/sh\n");
    fixture.write(".DS_Store", "junk");
    fixture
}

#[test]
fn manifest_lists_relative_paths_with_digest_and_size() {
    let fixture = golden_fixture();

    let snapshot = snapshot_conversation_adapter_package(&fixture.root).expect("snapshot package");

    assert_eq!(
        snapshot.manifest.keys().cloned().collect::<Vec<_>>(),
        vec!["a.txt".to_string(), "nested/b.sh".to_string()],
        "清单只包含真实文件，且按相对路径排序"
    );
    let alpha = &snapshot.manifest["a.txt"];
    assert_eq!(alpha.sha256, GOLDEN_ALPHA_SHA256);
    assert_eq!(alpha.bytes, 5);
    assert_eq!(snapshot.file_count(), 2);
    assert_eq!(snapshot.total_bytes(), 15);
}

#[test]
fn manifest_ignores_platform_noise_files() {
    let fixture = golden_fixture();
    fixture.write("Thumbs.db", "junk");
    fixture.write("desktop.ini", "junk");

    let snapshot = snapshot_conversation_adapter_package(&fixture.root).expect("snapshot package");

    assert_eq!(
        snapshot.file_count(),
        2,
        "忽略规则必须与整包哈希共用同一份清单"
    );
}

#[test]
fn whole_package_hash_is_derived_from_the_manifest() {
    let fixture = golden_fixture();

    let snapshot = snapshot_conversation_adapter_package(&fixture.root).expect("snapshot package");

    assert_eq!(
        snapshot.content_hash, GOLDEN_HASH,
        "整包哈希由清单按相对路径顺序派生"
    );
}

#[test]
fn snapshot_is_independent_of_creation_order() {
    let forward = Fixture::new();
    forward.write("a.txt", "alpha");
    forward.write("nested/b.sh", "#!/bin/sh\n");

    let backward = Fixture::new();
    backward.write("nested/b.sh", "#!/bin/sh\n");
    backward.write("a.txt", "alpha");

    let first = snapshot_conversation_adapter_package(&forward.root).expect("snapshot forward");
    let second = snapshot_conversation_adapter_package(&backward.root).expect("snapshot backward");

    assert_eq!(first, second, "同一内容必须得到同一清单与同一指纹");
}

#[test]
fn a_single_byte_change_moves_the_manifest_and_the_hash() {
    let fixture = golden_fixture();
    let before = snapshot_conversation_adapter_package(&fixture.root).expect("snapshot before");

    fixture.write("a.txt", "alphb");
    let after = snapshot_conversation_adapter_package(&fixture.root).expect("snapshot after");

    assert_ne!(
        before.manifest["a.txt"], after.manifest["a.txt"],
        "文件内容变化必须体现在清单条目上"
    );
    assert_ne!(
        before.content_hash, after.content_hash,
        "清单变化与整包指纹变化必须同时发生"
    );
}

#[test]
fn symlinks_are_rejected_instead_of_followed() {
    let fixture = golden_fixture();
    fs::write(fixture.root.join("outside.txt"), "outside").expect("write outside file");
    symlink(
        fixture.root.join("outside.txt"),
        fixture.root.join("link.txt"),
    )
    .expect("create symlink");

    let error =
        snapshot_conversation_adapter_package(&fixture.root).expect_err("包内软链接必须被拒绝");

    assert!(
        error.to_string().contains("symlinks"),
        "unexpected error: {error}"
    );
}
