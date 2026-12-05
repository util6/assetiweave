use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::*;

fn temp_root() -> TempDir {
    TempDir::new().expect("temp root")
}

/// Names present in `dir`, sorted. Missing directories read as empty.
fn entries_in(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .map(|entry| {
            entry
                .expect("dir entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// Builds `root/<relative>` as a directory holding one marker file and returns
/// the directory path.
async fn seed_dir(root: &Path, relative: &str, marker: &[u8]) -> PathBuf {
    let dir = root.join(relative);
    tokio::fs::create_dir_all(&dir).await.expect("seed dir");
    tokio::fs::write(dir.join("program"), marker)
        .await
        .expect("seed marker");
    dir
}

fn managed(root: &Path) -> ManagedRoot {
    ManagedRoot::new(root).expect("managed root")
}

#[tokio::test]
async fn removes_a_version_directory_inside_the_managed_root() {
    let package = temp_root();
    let versions = package.path().join("versions");
    let target = seed_dir(&versions, "1.0.0", b"v1").await;
    let sibling = seed_dir(&versions, "0.9.0", b"v0").await;

    let removed = managed(package.path())
        .remove_version_dir(Path::new("versions").join("1.0.0"))
        .await
        .expect("removal");

    assert!(removed, "an existing version directory reports removal");
    assert!(!target.exists(), "the version directory is gone");
    assert_eq!(
        tokio::fs::read(sibling.join("program"))
            .await
            .expect("sibling"),
        b"v0",
        "sibling versions are untouched"
    );
    assert!(package.path().is_dir(), "the managed root survives");
    let names = entries_in(&versions);
    assert_eq!(
        names,
        vec!["0.9.0".to_string()],
        "no scratch directory is left behind: {names:?}"
    );
}

#[tokio::test]
async fn removing_a_missing_version_is_idempotent() {
    let package = temp_root();
    tokio::fs::create_dir_all(package.path().join("versions"))
        .await
        .expect("versions");

    let removed = managed(package.path())
        .remove_version_dir("versions/2.0.0")
        .await
        .expect("idempotent removal");

    assert!(!removed, "an absent version is not reported as removed");
    assert_eq!(
        entries_in(&package.path().join("versions")),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn removing_under_a_missing_root_is_idempotent() {
    let workspace = temp_root();
    let absent_root = workspace.path().join("does-not-exist");

    let removed = managed(&absent_root)
        .remove_version_dir("versions/1.0.0")
        .await
        .expect("idempotent removal");

    assert!(!removed);
    assert!(!absent_root.exists(), "nothing is created on a no-op");
}

#[tokio::test]
async fn a_parent_segment_that_escapes_is_rejected_without_touching_disk() {
    let workspace = temp_root();
    let package = workspace.path().join("demo");
    tokio::fs::create_dir_all(&package).await.expect("package");
    let outside = seed_dir(workspace.path(), "outside", b"keep").await;

    let error = managed(&package)
        .remove_version_dir("../outside")
        .await
        .expect_err("parent segment");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(
        tokio::fs::read(outside.join("program")).await.is_ok(),
        "rejection must leave the escape target intact"
    );
}

#[tokio::test]
async fn an_absolute_path_outside_the_root_is_rejected_without_touching_disk() {
    let workspace = temp_root();
    let package = workspace.path().join("demo");
    tokio::fs::create_dir_all(&package).await.expect("package");
    let outside = seed_dir(workspace.path(), "outside", b"keep").await;

    let error = managed(&package)
        .remove_version_dir(&outside)
        .await
        .expect_err("absolute escape");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(outside.join("program").is_file(), "escape target untouched");
}

#[tokio::test]
async fn the_managed_root_itself_is_never_removed() {
    let package = temp_root();
    tokio::fs::create_dir_all(package.path().join("versions"))
        .await
        .expect("versions");

    let error = managed(package.path())
        .remove_version_dir(".")
        .await
        .expect_err("root target");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(package.path().is_dir(), "the managed root survives");
}

#[tokio::test]
async fn a_plain_file_target_is_rejected() {
    let package = temp_root();
    let file = package.path().join("1.0.0");
    tokio::fs::write(&file, b"file").await.expect("file");

    let error = managed(package.path())
        .remove_version_dir("1.0.0")
        .await
        .expect_err("file target");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(file.is_file(), "the file is untouched");
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_version_directory_that_escapes_is_rejected() {
    let workspace = temp_root();
    let package = workspace.path().join("demo");
    let versions = package.join("versions");
    tokio::fs::create_dir_all(&versions)
        .await
        .expect("versions");
    let outside = seed_dir(workspace.path(), "outside", b"keep").await;
    std::os::unix::fs::symlink(&outside, versions.join("1.0.0")).expect("symlink");

    let error = managed(&package)
        .remove_version_dir("versions/1.0.0")
        .await
        .expect_err("symlink escape");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(outside.join("program").is_file(), "link target untouched");
    assert!(
        versions.join("1.0.0").symlink_metadata().is_ok(),
        "the symlink entry itself is not deleted"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn an_intermediate_symlink_that_escapes_is_rejected() {
    let workspace = temp_root();
    let package = workspace.path().join("demo");
    tokio::fs::create_dir_all(&package).await.expect("package");
    let outside_versions = seed_dir(workspace.path(), "outside-versions", b"keep").await;
    seed_dir(&outside_versions, "1.0.0", b"v1").await;
    std::os::unix::fs::symlink(&outside_versions, package.join("versions")).expect("symlink");

    let error = managed(&package)
        .remove_version_dir("versions/1.0.0")
        .await
        .expect_err("intermediate symlink escape");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(
        outside_versions.join("1.0.0").join("program").is_file(),
        "escape target untouched"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_version_directory_pointing_inside_is_still_refused() {
    let package = temp_root();
    let versions = package.path().join("versions");
    let real = seed_dir(&versions, "real", b"v1").await;
    std::os::unix::fs::symlink(&real, versions.join("1.0.0")).expect("symlink");

    let error = managed(package.path())
        .remove_version_dir("versions/1.0.0")
        .await
        .expect_err("symlinked target");

    assert_eq!(error.code(), "plugin_managed_path_unsafe");
    assert!(
        real.join("program").is_file(),
        "the real directory is untouched"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn an_intermediate_symlink_inside_the_root_is_allowed() {
    let package = temp_root();
    let real_versions = seed_dir(package.path(), "real-versions", b"root").await;
    let target = seed_dir(&real_versions, "1.0.0", b"v1").await;
    let sibling = seed_dir(&real_versions, "0.9.0", b"v0").await;
    std::os::unix::fs::symlink(&real_versions, package.path().join("versions")).expect("symlink");

    let removed = managed(package.path())
        .remove_version_dir("versions/1.0.0")
        .await
        .expect("inside symlink allowed");

    assert!(removed);
    assert!(
        !target.exists(),
        "the physically resolved target is removed"
    );
    assert_eq!(
        tokio::fs::read(sibling.join("program"))
            .await
            .expect("sibling"),
        b"v0"
    );
}

#[tokio::test]
async fn a_relative_managed_root_is_refused_by_construction() {
    let error = ManagedRoot::new("relative/root").expect_err("relative root");
    assert_eq!(error.code(), "plugin_managed_path_unsafe");
}

#[test]
fn a_managed_root_with_a_parent_segment_is_refused() {
    // Consistent with `resolve` rejecting `..` in a target: an absolute root
    // that still carries `..` would shift the boundary, so it is refused too.
    let error = ManagedRoot::new("/opt/app/../escape").expect_err("root with parent segment");
    assert_eq!(error.code(), "plugin_managed_path_unsafe");
}

#[test]
fn resolve_strict_screens_candidates_without_touching_disk() {
    let root = ManagedRoot::new("/opt/app/runtimes").expect("root");
    assert_eq!(
        root.resolve_strict("/opt/app/runtimes/kiro/versions/1")
            .expect("inside"),
        PathBuf::from("/opt/app/runtimes/kiro/versions/1")
    );
    assert!(
        root.resolve_strict("/opt/app/runtimes").is_err(),
        "root itself"
    );
    assert!(
        root.resolve_strict("/opt/app/runtimes/../escape").is_err(),
        "parent traversal"
    );
    assert!(
        root.resolve_strict("/opt/app/other").is_err(),
        "outside the root"
    );
    let dot_err = root
        .resolve_strict("./kiro/versions/1")
        .expect_err("relative target with `.` is refused");
    assert_eq!(dot_err.code(), "plugin_managed_path_unsafe");
}

#[cfg(windows)]
#[test]
fn resolve_strict_supports_windows_drive_prefixes_and_blocks_drive_relative_escapes() {
    let root = ManagedRoot::new(r"C:\app\runtimes").expect("windows managed root");
    assert_eq!(
        root.resolve_strict(r"C:\app\runtimes\kiro\versions\1")
            .expect("inside windows root"),
        PathBuf::from(r"C:\app\runtimes\kiro\versions\1")
    );
    assert_eq!(
        root.resolve_strict(r"kiro\versions\1")
            .expect("relative inside windows root"),
        PathBuf::from(r"C:\app\runtimes\kiro\versions\1")
    );
    for escaped in [
        r"D:\app\runtimes\kiro\versions\1",
        r"C:relative",
        r"\root-only",
        r"C:\app\runtimes\..\escape",
    ] {
        let err = root
            .resolve_strict(escaped)
            .expect_err("must reject cross-drive or drive-relative escape");
        assert_eq!(err.code(), "plugin_managed_path_unsafe");
    }
}
