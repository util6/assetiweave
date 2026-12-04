use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tempfile::TempDir;

use super::*;
use crate::test_support::{
    sha256_hex, tar_gz_archive, zip_archive, ArchiveEntry, MockRegistryServer, MockReply,
};

fn temp_root() -> TempDir {
    TempDir::new().expect("temp root")
}

fn installer() -> ArtifactInstaller {
    ArtifactInstaller::with_defaults().expect("installer")
}

/// Writes `bytes` to `root/<name>` and returns the path.
async fn artifact_file(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(name);
    tokio::fs::write(&path, bytes)
        .await
        .expect("write artifact");
    path
}

fn target_for(root: &Path, version: &str) -> PathBuf {
    root.join("packages")
        .join("demo")
        .join("versions")
        .join(version)
}

fn local_zip_spec(path: &Path, archive: &[u8]) -> ArtifactSpec {
    ArtifactSpec::new(
        ArtifactSource::local(path),
        ArtifactFormat::Zip,
        sha256_hex(archive),
    )
}

fn local_tar_spec(path: &Path, archive: &[u8]) -> ArtifactSpec {
    ArtifactSpec::new(
        ArtifactSource::local(path),
        ArtifactFormat::TarGz,
        sha256_hex(archive),
    )
}

fn local_binary_spec(path: &Path, bytes: &[u8], name: &str) -> ArtifactSpec {
    ArtifactSpec::new(
        ArtifactSource::local(path),
        ArtifactFormat::Binary,
        sha256_hex(bytes),
    )
    .with_binary_name(name)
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

fn error_code(error: &RegistryError) -> &'static str {
    error.code()
}

/// Collects every progress tick so a test can assert order, monotonicity and
/// the terminal state.
#[derive(Clone, Default)]
struct ProgressLog(Arc<Mutex<Vec<ArtifactProgress>>>);

impl ProgressLog {
    fn reporter(&self) -> ProgressReporter {
        let ticks = Arc::clone(&self.0);
        ProgressReporter::from_fn(move |progress| {
            ticks.lock().expect("progress log").push(progress);
        })
    }

    fn ticks(&self) -> Vec<ArtifactProgress> {
        self.0.lock().expect("progress log").clone()
    }

    fn phases(&self) -> Vec<ArtifactPhase> {
        self.ticks().iter().map(|tick| tick.phase).collect()
    }

    fn last(&self) -> ArtifactProgress {
        *self.ticks().last().expect("at least one progress tick")
    }
}

#[tokio::test]
async fn local_binary_artifact_installs_an_executable_file() {
    let root = temp_root();
    let payload = b"#!/bin/sh\necho plugin\n";
    let artifact = artifact_file(root.path(), "plugin-1.0.0", payload).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = local_binary_spec(&artifact, payload, "demo-plugin");

    let installed = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect("install");

    assert_eq!(installed.target_dir, target);
    assert_eq!(installed.sha256, sha256_hex(payload));
    assert_eq!(installed.bytes, payload.len() as u64);
    assert_eq!(installed.entries, 1);
    assert!(!installed.replaced_existing);
    let program = target.join("demo-plugin");
    assert_eq!(
        tokio::fs::read(&program).await.expect("read program"),
        payload
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&program)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "binary must be executable: {mode:o}");
    }
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        ["1.0.0".to_string()],
        "staging must not outlive a successful install"
    );
}

#[tokio::test]
async fn sha256_mismatch_leaves_no_trace() {
    let root = temp_root();
    let payload = b"payload";
    let artifact = artifact_file(root.path(), "pkg.bin", payload).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = ArtifactSpec::new(
        ArtifactSource::local(&artifact),
        ArtifactFormat::Binary,
        sha256_hex(b"something else"),
    )
    .with_binary_name("demo-plugin");

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("hash mismatch must reject the install");

    assert_eq!(error_code(&error), "plugin_artifact_hash_mismatch");
    assert!(!target.exists(), "target must not be created");
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new(),
        "no staging residue is allowed after a failure"
    );
}

#[tokio::test]
async fn missing_sha256_is_rejected_before_any_read() {
    let root = temp_root();
    let artifact = artifact_file(root.path(), "pkg.bin", b"payload").await;
    let target = target_for(root.path(), "1.0.0");
    let spec = ArtifactSpec::new(
        ArtifactSource::local(&artifact),
        ArtifactFormat::Binary,
        "   ",
    );

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("a missing digest must be rejected");

    assert_eq!(error_code(&error), "plugin_artifact_hash_missing");
    assert!(!target.exists());
}

#[tokio::test]
async fn malformed_sha256_is_rejected() {
    let root = temp_root();
    let artifact = artifact_file(root.path(), "pkg.bin", b"payload").await;
    let target = target_for(root.path(), "1.0.0");

    for bad in ["abc", &"z".repeat(64), &"a".repeat(63)] {
        let spec = ArtifactSpec::new(
            ArtifactSource::local(&artifact),
            ArtifactFormat::Binary,
            bad.to_string(),
        );
        let error = installer()
            .install(&spec, &target, ProgressReporter::none())
            .await
            .expect_err("malformed digest must be rejected");
        assert_eq!(error_code(&error), "plugin_artifact_hash_invalid");
    }
    assert!(!target.exists());
}

#[tokio::test]
async fn zip_artifact_is_unpacked_into_the_target() {
    let root = temp_root();
    let archive = zip_archive(&[
        ArchiveEntry::file("manifest.json", br#"{"name":"demo"}"#),
        ArchiveEntry::executable("bin/demo", b"#!/bin/sh\n"),
    ]);
    let artifact = artifact_file(root.path(), "pkg.zip", &archive).await;
    let target = target_for(root.path(), "1.0.0");

    let installed = installer()
        .install(
            &local_zip_spec(&artifact, &archive),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install zip");

    assert_eq!(installed.entries, 2);
    assert_eq!(
        tokio::fs::read(target.join("manifest.json"))
            .await
            .expect("manifest"),
        br#"{"name":"demo"}"#
    );
    assert!(target.join("bin/demo").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(target.join("bin/demo"))
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "zip mode must be preserved: {mode:o}");
    }
}

#[tokio::test]
async fn tar_gz_artifact_is_unpacked_into_the_target() {
    let root = temp_root();
    let archive = tar_gz_archive(&[
        ArchiveEntry::dir("package"),
        ArchiveEntry::file("package/manifest.json", br#"{"name":"demo"}"#),
        ArchiveEntry::executable("package/run", b"#!/bin/sh\n"),
    ]);
    let artifact = artifact_file(root.path(), "pkg.tar.gz", &archive).await;
    let target = target_for(root.path(), "1.0.0");

    let installed = installer()
        .install(
            &local_tar_spec(&artifact, &archive),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install tar.gz");

    assert_eq!(installed.entries, 2);
    assert!(target.join("package/manifest.json").is_file());
    assert!(target.join("package/run").is_file());
}

/// Asserts the archive is rejected and that nothing appeared outside the target.
async fn expect_rejected_archive(
    entries: &[ArchiveEntry],
    format: ArtifactFormat,
    expected_code: &str,
) {
    let root = temp_root();
    let (name, bytes) = match format {
        ArtifactFormat::Zip => ("pkg.zip", zip_archive(entries)),
        ArtifactFormat::TarGz => ("pkg.tar.gz", tar_gz_archive(entries)),
        ArtifactFormat::Binary => unreachable!("archive helper"),
    };
    let artifact = artifact_file(root.path(), name, &bytes).await;
    let target = target_for(root.path(), "1.0.0");

    let error = installer()
        .install(
            &ArtifactSpec::new(ArtifactSource::local(&artifact), format, sha256_hex(&bytes)),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect_err("hostile archive must be rejected");

    assert_eq!(error_code(&error), expected_code, "got: {error}");
    assert!(!target.exists(), "target must not be created");
    assert!(
        !root.path().join("escape.txt").exists(),
        "nothing may be written outside the target"
    );
    assert!(
        !root.path().join("packages").join("escape.txt").exists(),
        "nothing may be written above the versions directory"
    );
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn zip_path_traversal_is_rejected() {
    expect_rejected_archive(
        &[ArchiveEntry::file("../../escape.txt", b"escape")],
        ArtifactFormat::Zip,
        "plugin_artifact_unsafe_entry",
    )
    .await;
}

#[tokio::test]
async fn zip_absolute_path_is_rejected() {
    expect_rejected_archive(
        &[ArchiveEntry::file("/tmp/escape.txt", b"escape")],
        ArtifactFormat::Zip,
        "plugin_artifact_unsafe_entry",
    )
    .await;
}

#[tokio::test]
async fn zip_symlink_is_rejected() {
    expect_rejected_archive(
        &[
            ArchiveEntry::file("package/manifest.json", b"{}"),
            ArchiveEntry::symlink("package/latest", "/etc/passwd"),
        ],
        ArtifactFormat::Zip,
        "plugin_artifact_unsafe_entry",
    )
    .await;
}

#[tokio::test]
async fn zip_case_insensitive_collision_is_rejected() {
    expect_rejected_archive(
        &[
            ArchiveEntry::file("Package/Adapter.js", b"upper"),
            ArchiveEntry::file("package/adapter.js", b"lower"),
        ],
        ArtifactFormat::Zip,
        "plugin_artifact_path_collision",
    )
    .await;
}

#[tokio::test]
async fn zip_windows_reserved_name_is_rejected() {
    expect_rejected_archive(
        &[ArchiveEntry::file("package/CON.txt", b"reserved")],
        ArtifactFormat::Zip,
        "plugin_artifact_unsafe_entry",
    )
    .await;
}

#[tokio::test]
async fn tar_gz_path_traversal_is_rejected() {
    expect_rejected_archive(
        &[ArchiveEntry::file("package/../../../escape.txt", b"escape")],
        ArtifactFormat::TarGz,
        "plugin_artifact_unsafe_entry",
    )
    .await;
}

#[tokio::test]
async fn tar_gz_symlink_is_rejected() {
    expect_rejected_archive(
        &[ArchiveEntry::symlink("package/latest", "/etc/passwd")],
        ArtifactFormat::TarGz,
        "plugin_artifact_unsafe_entry",
    )
    .await;
}

#[tokio::test]
async fn entry_count_cap_is_enforced() {
    let root = temp_root();
    let archive = zip_archive(&[
        ArchiveEntry::file("a.txt", b"a"),
        ArchiveEntry::file("b.txt", b"b"),
    ]);
    let artifact = artifact_file(root.path(), "pkg.zip", &archive).await;
    let target = target_for(root.path(), "1.0.0");
    let options = ArtifactInstallOptions {
        max_entries: 1,
        ..ArtifactInstallOptions::default()
    };
    let error = ArtifactInstaller::new(options)
        .expect("installer")
        .install(
            &local_zip_spec(&artifact, &archive),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect_err("entry cap must be enforced");

    assert_eq!(error_code(&error), "plugin_artifact_too_many_entries");
    assert!(!target.exists());
}

#[tokio::test]
async fn extraction_byte_cap_is_enforced() {
    let root = temp_root();
    // Highly compressible 1 MiB file: a stand-in for a decompression bomb.
    let archive = zip_archive(&[ArchiveEntry::file("big.bin", vec![0_u8; 1024 * 1024])]);
    let artifact = artifact_file(root.path(), "pkg.zip", &archive).await;
    let target = target_for(root.path(), "1.0.0");
    let options = ArtifactInstallOptions {
        max_extracted_bytes: 1024,
        ..ArtifactInstallOptions::default()
    };
    let error = ArtifactInstaller::new(options)
        .expect("installer")
        .install(
            &local_zip_spec(&artifact, &archive),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect_err("extraction cap must be enforced");

    assert_eq!(error_code(&error), "plugin_artifact_extracted_too_large");
    assert!(!target.exists());
}

#[tokio::test]
async fn download_byte_cap_is_enforced() {
    let root = temp_root();
    let payload = vec![7_u8; 64 * 1024];
    let artifact = artifact_file(root.path(), "pkg.bin", &payload).await;
    let target = target_for(root.path(), "1.0.0");
    let options = ArtifactInstallOptions {
        max_download_bytes: 1024,
        ..ArtifactInstallOptions::default()
    };
    let error = ArtifactInstaller::new(options)
        .expect("installer")
        .install(
            &local_binary_spec(&artifact, &payload, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect_err("download cap must be enforced");

    assert_eq!(error_code(&error), "plugin_artifact_download_too_large");
    assert!(!target.exists());
}

#[tokio::test]
async fn installing_a_new_version_replaces_the_previous_one_atomically() {
    let root = temp_root();
    let target = target_for(root.path(), "1.0.0");
    let first = b"#!/bin/sh\necho v1\n";
    let artifact = artifact_file(root.path(), "v1", first).await;
    installer()
        .install(
            &local_binary_spec(&artifact, first, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install v1");

    let second = b"#!/bin/sh\necho v2\n";
    let artifact = artifact_file(root.path(), "v2", second).await;
    let installed = installer()
        .install(
            &local_binary_spec(&artifact, second, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install v2");

    assert!(installed.replaced_existing);
    assert_eq!(
        tokio::fs::read(target.join("demo")).await.expect("read"),
        second
    );
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        ["1.0.0".to_string()],
        "the parked previous version must be removed after a successful swap"
    );
}

#[tokio::test]
async fn failed_promotion_restores_the_previous_version() {
    let root = temp_root();
    let target = target_for(root.path(), "1.0.0");
    let first = b"#!/bin/sh\necho v1\n";
    let artifact = artifact_file(root.path(), "v1", first).await;
    installer()
        .install(
            &local_binary_spec(&artifact, first, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install v1");

    let second = b"#!/bin/sh\necho v2\n";
    let artifact = artifact_file(root.path(), "v2", second).await;
    crate::artifact_swap::faults::arm_promotion_failure();
    let error = installer()
        .install(
            &local_binary_spec(&artifact, second, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect_err("the injected promotion failure must surface");

    assert_eq!(error_code(&error), "plugin_artifact_swap_failed");
    assert!(
        matches!(
            error,
            RegistryError::ArtifactSwapFailed {
                rolled_back: true,
                ..
            }
        ),
        "the previous version must have been restored: {error}"
    );
    assert_eq!(
        tokio::fs::read(target.join("demo")).await.expect("read v1"),
        first,
        "the previous version must still be runnable"
    );
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        ["1.0.0".to_string()],
        "no backup or staging directory may survive a rollback"
    );
}

#[tokio::test]
async fn hash_mismatch_keeps_the_previous_version_runnable() {
    let root = temp_root();
    let target = target_for(root.path(), "1.0.0");
    let first = b"#!/bin/sh\necho v1\n";
    let artifact = artifact_file(root.path(), "v1", first).await;
    installer()
        .install(
            &local_binary_spec(&artifact, first, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install v1");

    let second = b"#!/bin/sh\necho v2\n";
    let artifact = artifact_file(root.path(), "v2", second).await;
    let tampered = b"#!/bin/sh\necho evil\n";
    let error = installer()
        .install(
            &local_binary_spec(&artifact, second, "demo").with_size(tampered.len() as u64),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("correct hash installs");

    assert!(error.replaced_existing);
    // Now the mismatching attempt: the spec claims the tampered digest.
    let wrong = ArtifactSpec::new(
        ArtifactSource::local(&artifact),
        ArtifactFormat::Binary,
        sha256_hex(tampered),
    )
    .with_binary_name("demo");
    let error = installer()
        .install(&wrong, &target, ProgressReporter::none())
        .await
        .expect_err("mismatching digest must be rejected");

    assert_eq!(error_code(&error), "plugin_artifact_hash_mismatch");
    assert_eq!(
        tokio::fs::read(target.join("demo")).await.expect("read"),
        second,
        "the previous version must survive a rejected upgrade"
    );
}

#[tokio::test]
async fn progress_ticks_are_byte_denominated_and_end_at_complete() {
    let root = temp_root();
    let payload = vec![9_u8; 200 * 1024];
    let artifact = artifact_file(root.path(), "pkg.bin", &payload).await;
    let target = target_for(root.path(), "1.0.0");
    let log = ProgressLog::default();

    installer()
        .install(
            &local_binary_spec(&artifact, &payload, "demo"),
            &target,
            log.reporter(),
        )
        .await
        .expect("install");

    let ticks = log.ticks();
    assert!(ticks.len() >= 3, "expected chunked ticks, got {ticks:?}");
    assert_eq!(ticks[0].phase, ArtifactPhase::Downloading);
    let downloads: Vec<ArtifactProgress> = ticks
        .iter()
        .copied()
        .filter(|tick| tick.phase == ArtifactPhase::Downloading)
        .collect();
    assert!(
        downloads
            .windows(2)
            .all(|pair| pair[1].done >= pair[0].done),
        "download progress must advance monotonically: {downloads:?}"
    );
    let last = log.last();
    assert!(last.is_complete());
    assert_eq!(last.done, payload.len() as u64);
    assert_eq!(last.total, payload.len() as u64);
    assert_eq!(last.fraction(), 1.0);
    for phase in [
        ArtifactPhase::Verifying,
        ArtifactPhase::Extracting,
        ArtifactPhase::Committing,
    ] {
        assert!(log.phases().contains(&phase), "missing {phase:?} tick");
    }
}

#[tokio::test]
async fn remote_artifact_streams_from_a_loopback_registry() {
    let root = temp_root();
    let archive = zip_archive(&[ArchiveEntry::file("manifest.json", b"{}")]);
    let body = archive.clone();
    let server = MockRegistryServer::start(move |_| MockReply::ok(body.clone(), "art-1")).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = ArtifactSpec::new(
        ArtifactSource::remote(server.url("pkg.zip")),
        ArtifactFormat::Zip,
        sha256_hex(&archive),
    );
    let log = ProgressLog::default();

    let installed = installer()
        .install(&spec, &target, log.reporter())
        .await
        .expect("install from loopback");

    assert_eq!(installed.bytes, archive.len() as u64);
    assert!(target.join("manifest.json").is_file());
    assert_eq!(log.last().fraction(), 1.0);
    assert_eq!(server.request_count(), 1);
}

#[tokio::test]
async fn verifier_rejection_keeps_the_previous_version() {
    let root = temp_root();
    let target = target_for(root.path(), "1.0.0");
    let first = b"#!/bin/sh\necho v1\n";
    let artifact = artifact_file(root.path(), "v1", first).await;
    installer()
        .install(
            &local_binary_spec(&artifact, first, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect("install v1");

    let second = b"#!/bin/sh\necho v2\n";
    let artifact = artifact_file(root.path(), "v2", second).await;
    let spec = local_binary_spec(&artifact, second, "demo").with_verifier(|payload| {
        if payload.join("manifest.json").is_file() {
            Ok(())
        } else {
            Err("manifest.json is missing".to_string())
        }
    });
    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("verifier must abort the install");

    assert_eq!(error_code(&error), "plugin_artifact_verification_failed");
    assert_eq!(
        tokio::fs::read(target.join("demo")).await.expect("read v1"),
        first
    );
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        ["1.0.0".to_string()]
    );
}

#[tokio::test]
async fn binary_without_a_name_is_rejected() {
    let root = temp_root();
    let payload = b"payload";
    let artifact = artifact_file(root.path(), "pkg.bin", payload).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = ArtifactSpec::new(
        ArtifactSource::local(&artifact),
        ArtifactFormat::Binary,
        sha256_hex(payload),
    );

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("a binary without a name cannot be installed");

    assert_eq!(error_code(&error), "plugin_artifact_unsafe_entry");
    assert!(!target.exists());
}

#[tokio::test]
async fn relative_target_is_rejected() {
    let root = temp_root();
    let payload = b"payload";
    let artifact = artifact_file(root.path(), "pkg.bin", payload).await;
    let error = installer()
        .install(
            &local_binary_spec(&artifact, payload, "demo"),
            Path::new("relative/versions/1.0.0"),
            ProgressReporter::none(),
        )
        .await
        .expect_err("a relative target must be rejected");

    assert_eq!(error_code(&error), "plugin_artifact_target_unsafe");
}

#[cfg(unix)]
#[tokio::test]
async fn symlinked_target_is_rejected() {
    let root = temp_root();
    let payload = b"payload";
    let artifact = artifact_file(root.path(), "pkg.bin", payload).await;
    let outside = root.path().join("outside");
    tokio::fs::create_dir_all(&outside).await.expect("outside");
    let target = root.path().join("versions").join("1.0.0");
    tokio::fs::create_dir_all(target.parent().expect("parent"))
        .await
        .expect("versions");
    std::os::unix::fs::symlink(&outside, &target).expect("symlink");

    let error = installer()
        .install(
            &local_binary_spec(&artifact, payload, "demo"),
            &target,
            ProgressReporter::none(),
        )
        .await
        .expect_err("a symlinked target must be rejected");

    assert_eq!(error_code(&error), "plugin_artifact_target_unsafe");
    assert_eq!(entries_in(&outside), Vec::<String>::new());
}
