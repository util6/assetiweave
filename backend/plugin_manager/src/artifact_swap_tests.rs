use std::path::Path;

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

/// Creates a staging tree *next to* the version directory, exactly where a real
/// install would put it, and returns the payload path.
/// Parked previous versions still sitting in `dir`.
fn backups_in(dir: &Path) -> Vec<String> {
    entries_in(dir)
        .into_iter()
        .filter(|name| name.starts_with(PREVIOUS_PREFIX))
        .collect()
}

async fn seed_payload(versions_dir: &Path, label: &str, body: &[u8]) -> std::path::PathBuf {
    tokio::fs::create_dir_all(versions_dir)
        .await
        .expect("versions dir");
    let payload = versions_dir
        .join(STAGING_ROOT_NAME)
        .join(label)
        .join("payload");
    tokio::fs::create_dir_all(&payload)
        .await
        .expect("payload dir");
    tokio::fs::write(payload.join("program"), body)
        .await
        .expect("payload file");
    payload
}

#[tokio::test]
async fn a_fresh_install_moves_the_payload_without_parking_anything() {
    let root = temp_root();
    let versions = root.path().join("versions");
    let target = versions.join("1.0.0");
    let payload = seed_payload(&versions, "1.0.0", b"v1").await;

    let replaced = commit(&payload, &target).await.expect("commit");

    assert!(!replaced);
    assert_eq!(
        tokio::fs::read(target.join("program")).await.expect("read"),
        b"v1"
    );
    assert!(backups_in(&versions).is_empty(), "nothing was parked");
}

#[tokio::test]
async fn replacing_a_version_removes_the_parked_copy() {
    let root = temp_root();
    let versions = root.path().join("versions");
    let target = versions.join("1.0.0");
    tokio::fs::create_dir_all(&target).await.expect("target");
    tokio::fs::write(target.join("program"), b"v1")
        .await
        .expect("v1");
    let payload = seed_payload(&versions, "next", b"v2").await;

    let replaced = commit(&payload, &target).await.expect("commit");

    assert!(replaced);
    assert_eq!(
        tokio::fs::read(target.join("program")).await.expect("read"),
        b"v2"
    );
    assert!(
        backups_in(&versions).is_empty(),
        "the parked previous version must not survive: {:?}",
        entries_in(&versions)
    );
}

#[tokio::test]
async fn a_failed_promotion_restores_the_parked_version() {
    let root = temp_root();
    let versions = root.path().join("versions");
    let target = versions.join("1.0.0");
    tokio::fs::create_dir_all(&target).await.expect("target");
    tokio::fs::write(target.join("program"), b"v1")
        .await
        .expect("v1");
    let payload = seed_payload(&versions, "next", b"v2").await;

    faults::arm_promotion_failure();
    let error = commit(&payload, &target)
        .await
        .expect_err("injected failure");

    assert!(
        matches!(
            error,
            RegistryError::ArtifactSwapFailed {
                rolled_back: true,
                ..
            }
        ),
        "{error}"
    );
    assert_eq!(
        tokio::fs::read(target.join("program")).await.expect("read"),
        b"v1",
        "the previous version must be back in place"
    );
    assert!(
        backups_in(&versions).is_empty(),
        "the backup must be consumed by the restore: {:?}",
        entries_in(&versions)
    );
}

#[tokio::test]
async fn a_missing_payload_surfaces_as_a_swap_failure() {
    let root = temp_root();
    let target = root.path().join("versions").join("1.0.0");
    let payload = root.path().join("absent");

    let error = commit(&payload, &target)
        .await
        .expect_err("missing payload");

    assert!(matches!(
        error,
        RegistryError::ArtifactSwapFailed {
            rolled_back: false,
            ..
        }
    ));
    assert!(!target.exists());
}

#[tokio::test]
async fn staging_trees_are_created_next_to_the_target_and_removed() {
    let root = temp_root();
    let target = root
        .path()
        .join("packages")
        .join("demo")
        .join("versions")
        .join("1.0.0");

    let staging = StagingDir::create(&target).await.expect("staging");

    assert!(staging
        .payload_path()
        .starts_with(target.parent().expect("parent")));
    assert!(staging
        .artifact_path()
        .starts_with(target.parent().expect("parent")));
    assert!(staging.payload_path().is_dir());
    assert_ne!(staging.artifact_path(), staging.payload_path());
    let versions = target.parent().expect("parent").to_path_buf();
    assert_eq!(entries_in(&versions), [STAGING_ROOT_NAME.to_string()]);

    staging.remove().await;

    assert_eq!(
        entries_in(&versions),
        Vec::<String>::new(),
        "the shared staging root must disappear once it is empty"
    );
}

#[tokio::test]
async fn a_relative_target_is_unsafe() {
    let error = validate_target(Path::new("versions/1.0.0"))
        .await
        .expect_err("relative");
    assert_eq!(error.code(), "plugin_artifact_target_unsafe");
}

#[tokio::test]
async fn a_filesystem_root_is_unsafe() {
    let error = validate_target(Path::new("/")).await.expect_err("root");
    assert_eq!(error.code(), "plugin_artifact_target_unsafe");
}

#[tokio::test]
async fn a_target_with_parent_segments_is_unsafe() {
    let error = validate_target(Path::new("/tmp/versions/../1.0.0"))
        .await
        .expect_err("parent segment");
    assert_eq!(error.code(), "plugin_artifact_target_unsafe");
}

#[tokio::test]
async fn an_existing_file_target_is_unsafe() {
    let root = temp_root();
    let target = root.path().join("1.0.0");
    tokio::fs::write(&target, b"file").await.expect("file");

    let error = validate_target(&target).await.expect_err("file target");
    assert_eq!(error.code(), "plugin_artifact_target_unsafe");
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlinked_target_is_unsafe() {
    let root = temp_root();
    let outside = root.path().join("outside");
    tokio::fs::create_dir_all(&outside).await.expect("outside");
    let target = root.path().join("1.0.0");
    std::os::unix::fs::symlink(&outside, &target).expect("symlink");

    let error = validate_target(&target).await.expect_err("symlink target");
    assert_eq!(error.code(), "plugin_artifact_target_unsafe");
}
