use std::{collections::BTreeMap, fs, path::Path};

use super::*;

const RELEASE_ID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn environment_with_path(path: &Path) -> BTreeMap<String, String> {
    BTreeMap::from([("PATH".to_string(), path.to_string_lossy().to_string())])
}

fn install_managed_release(root: &Path, platform: AntigravityPlatform) -> PathBuf {
    let release = root.join("versions").join(RELEASE_ID);
    fs::create_dir_all(&release).expect("release dir");
    let executable_name = platform.managed_executable_name();
    let executable = release.join(executable_name);
    fs::write(&executable, b"binary").expect("executable");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let record = serde_json::json!({
        "releaseId": RELEASE_ID,
        "version": "1.5.8",
        "executable": { "name": executable_name, "bytes": 6 }
    });
    fs::write(
        release.join(".install-complete.json"),
        serde_json::to_vec(&record).expect("record"),
    )
    .expect("record write");
    fs::write(
        root.join("active.json"),
        serde_json::to_vec(&serde_json::json!({ "releaseId": RELEASE_ID })).expect("active"),
    )
    .expect("active write");
    executable
}

#[test]
fn resolve_prefers_the_active_managed_release() {
    let root = tempfile::tempdir().expect("tempdir");
    let executable = install_managed_release(root.path(), AntigravityPlatform::MacOs);
    let installation = AntigravityInstallation::new(root.path().to_path_buf());
    let resolved = installation
        .resolve(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect("managed");
    assert_eq!(resolved.executable_path, executable);
    assert_eq!(resolved.source, AntigravityExecutableSource::Managed);
    assert_eq!(resolved.version.as_deref(), Some("1.5.8"));
    assert_eq!(
        resolved.managed_version_directory,
        Some(root.path().join("versions").join(RELEASE_ID))
    );
}

#[test]
fn override_wins_and_must_be_executable() {
    let root = tempfile::tempdir().expect("tempdir");
    install_managed_release(root.path(), AntigravityPlatform::MacOs);
    let override_path = root.path().join("custom-agy");
    fs::write(&override_path, b"#!/bin/sh").expect("override");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&override_path, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let installation = AntigravityInstallation::new(root.path().to_path_buf());
    let resolved = installation
        .resolve(
            Some(&override_path),
            &BTreeMap::new(),
            AntigravityPlatform::MacOs,
        )
        .expect("override");
    assert_eq!(resolved.source, AntigravityExecutableSource::Override);
    assert_eq!(resolved.executable_path, override_path);

    let missing = root.path().join("missing-agy");
    let error = installation
        .resolve(Some(&missing), &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect_err("missing override rejected");
    assert!(matches!(error, ProviderError::RuntimeUnavailable { .. }));
}

#[test]
fn falls_back_to_agy_on_path() {
    let root = tempfile::tempdir().expect("tempdir");
    let bin = root.path().join("bin");
    fs::create_dir_all(&bin).expect("bin");
    let agy = bin.join("agy");
    fs::write(&agy, b"#!/bin/sh").expect("agy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&agy, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    let installation = AntigravityInstallation::new(root.path().join("managed"));
    let resolved = installation
        .resolve(
            None,
            &environment_with_path(&bin),
            AntigravityPlatform::MacOs,
        )
        .expect("path");
    assert_eq!(resolved.source, AntigravityExecutableSource::Path);
    assert_eq!(resolved.executable_path, agy);
}

#[test]
fn missing_runtime_reports_an_install_action() {
    let root = tempfile::tempdir().expect("tempdir");
    let installation = AntigravityInstallation::new(root.path().to_path_buf());
    let error = installation
        .resolve(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect_err("missing");
    match error {
        ProviderError::RuntimeUnavailable { message } => {
            assert!(message.contains("not installed"));
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn lease_blocks_runtime_removal_until_dropped() {
    let root = tempfile::tempdir().expect("tempdir");
    install_managed_release(root.path(), AntigravityPlatform::MacOs);
    let installation = AntigravityInstallation::new(root.path().to_path_buf());
    let (_, lease) = installation
        .acquire(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect("lease");
    assert_eq!(installation.active_lease_count(), 1);
    let error = installation
        .remove_managed_runtime()
        .expect_err("lease blocks removal");
    assert!(format!("{error}").contains("Stop Antigravity sessions"));
    assert!(root.path().join("active.json").exists());

    drop(lease);
    assert_eq!(installation.active_lease_count(), 0);
    installation.remove_managed_runtime().expect("remove");
    assert!(!root.path().join("active.json").exists());
}

#[test]
fn leases_are_shared_across_instances_of_the_same_installation() {
    let root = tempfile::tempdir().expect("tempdir");
    install_managed_release(root.path(), AntigravityPlatform::MacOs);
    let installation = AntigravityInstallation::new(root.path().to_path_buf());
    let clone = installation.clone();
    let (_, first) = installation
        .acquire(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect("first");
    let (_, second) = clone
        .acquire(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect("second");
    assert_eq!(clone.active_lease_count(), 2);
    drop(first);
    assert_eq!(installation.active_lease_count(), 1);
    drop(second);
    assert_eq!(installation.active_lease_count(), 0);
}

#[test]
fn tampered_managed_executable_is_rejected() {
    let root = tempfile::tempdir().expect("tempdir");
    let executable = install_managed_release(root.path(), AntigravityPlatform::MacOs);
    fs::write(&executable, b"binary plus extra").expect("tamper");
    let installation = AntigravityInstallation::new(root.path().to_path_buf());
    let error = installation
        .resolve(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect_err("changed runtime");
    assert!(format!("{error}").contains("changed on disk"));
}

#[test]
fn a_linked_release_directory_is_rejected() {
    #[cfg(unix)]
    {
        let root = tempfile::tempdir().expect("tempdir");
        let outside = root.path().join("outside-release");
        fs::create_dir_all(&outside).expect("outside");
        fs::create_dir_all(root.path().join("versions")).expect("versions");
        std::os::unix::fs::symlink(&outside, root.path().join("versions").join(RELEASE_ID))
            .expect("symlink");
        fs::write(
            root.path().join("active.json"),
            format!("{{\"releaseId\":\"{RELEASE_ID}\"}}"),
        )
        .expect("active");
        let installation = AntigravityInstallation::new(root.path().to_path_buf());
        let error = installation
            .resolve(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
            .expect_err("linked release");
        assert!(format!("{error}").contains("link"));
    }
}

#[test]
fn managed_runtime_root_is_stable() {
    let root = managed_runtime_root(Path::new("/state"), AntigravityPlatform::MacOs, "aarch64");
    assert_eq!(
        root,
        Path::new("/state/tools/antigravity-acp/macos-aarch64")
    );
}

#[cfg(unix)]
#[test]
fn resolves_a_homebrew_style_symlinked_cli_on_path() {
    use std::os::unix::fs::{symlink, PermissionsExt as _};

    let root = tempfile::tempdir().expect("tempdir");
    let bin = root.path().join("bin");
    let caskroom = root.path().join("Caskroom");
    fs::create_dir_all(&bin).expect("bin");
    fs::create_dir_all(&caskroom).expect("caskroom");
    let real = caskroom.join("agy");
    fs::write(&real, b"#!/bin/sh\n").expect("wrapper");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).expect("mode");
    // Homebrew exposes `/opt/homebrew/bin/agy` as a link into the Caskroom wrapper.
    symlink(&real, bin.join("agy")).expect("symlink");

    let installation = AntigravityInstallation::new(root.path().join("managed"));
    let resolved = installation
        .resolve(
            None,
            &environment_with_path(&bin),
            AntigravityPlatform::MacOs,
        )
        .expect("a symlinked Homebrew CLI counts as installed");
    assert_eq!(resolved.source, AntigravityExecutableSource::Path);
    assert_eq!(resolved.executable_path, bin.join("agy"));
}

#[cfg(unix)]
#[test]
fn a_symlink_to_something_that_is_not_an_executable_file_is_rejected() {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir().expect("tempdir");
    let bin = root.path().join("bin");
    fs::create_dir_all(&bin).expect("bin");
    // Dangling link: the target does not exist.
    symlink(root.path().join("missing"), bin.join("agy")).expect("symlink");

    let installation = AntigravityInstallation::new(root.path().join("managed"));
    assert!(installation
        .resolve(
            None,
            &environment_with_path(&bin),
            AntigravityPlatform::MacOs
        )
        .is_err());
}

#[test]
fn fallback_search_dirs_locate_agy_when_path_is_empty() {
    let root = tempfile::tempdir().expect("tempdir");
    let fallback = root.path().join("homebrew/bin");
    fs::create_dir_all(&fallback).expect("fallback dir");
    let agy = fallback.join("agy");
    fs::write(&agy, b"#!/bin/sh\n").expect("agy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&agy, fs::Permissions::from_mode(0o755)).expect("mode");
    }

    let without_fallback = AntigravityInstallation::new(root.path().join("managed"));
    assert!(without_fallback
        .resolve(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .is_err());

    let with_fallback = AntigravityInstallation::new(root.path().join("managed"))
        .with_fallback_search_dirs(vec![fallback]);
    let resolved = with_fallback
        .resolve(None, &BTreeMap::new(), AntigravityPlatform::MacOs)
        .expect("resolved from fallback dir");
    assert_eq!(resolved.source, AntigravityExecutableSource::Path);
    assert_eq!(resolved.executable_path, agy);
}
