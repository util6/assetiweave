//! Acceptance tests for the explicit digest-verification policy (#359).
//!
//! Every assertion goes through the public [`ArtifactInstaller::install`] seam:
//! real socket mock registry, real archive builders, real temp directories. The
//! expected values (digests, byte caps, HTTP status codes) come from the issue's
//! acceptance criteria, never recomputed with the production helpers under test.

use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::*;
use crate::artifact::{
    ArtifactFormat, ArtifactInstallOptions, ArtifactInstaller, ArtifactSource, ArtifactSpec,
    ProgressReporter,
};
use crate::test_support::{
    sha256_hex, tar_gz_archive, zip_archive, ArchiveEntry, MockRegistryServer, MockReply,
};

fn temp_root() -> TempDir {
    TempDir::new().expect("temp root")
}

fn installer() -> ArtifactInstaller {
    ArtifactInstaller::with_defaults().expect("installer")
}

fn installer_with(options: ArtifactInstallOptions) -> ArtifactInstaller {
    ArtifactInstaller::new(options).expect("installer")
}

fn target_for(root: &Path, version: &str) -> PathBuf {
    root.join("packages")
        .join("demo")
        .join("versions")
        .join(version)
}

async fn artifact_file(root: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = root.join(name);
    tokio::fs::write(&path, bytes)
        .await
        .expect("write artifact");
    path
}

/// Names present in `dir`, sorted. A missing directory reads as empty, which is
/// exactly the "no staging residue" assertion we want.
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

/// A spec that explicitly opts into the unsigned-digest policy.
fn allow_unsigned(spec: ArtifactSpec) -> ArtifactSpec {
    spec.with_verification(VerificationPolicy::AllowUnsigned)
}

/// An unsigned remote artifact (no digest) of the given format.
fn unsigned_remote(url: impl Into<String>, format: ArtifactFormat) -> ArtifactSpec {
    allow_unsigned(ArtifactSpec::new(ArtifactSource::remote(url), format, ""))
}

// -- default policy ---------------------------------------------------------

#[test]
fn the_default_policy_requires_a_digest() {
    assert_eq!(
        VerificationPolicy::default(),
        VerificationPolicy::RequireDigest
    );
    let spec = ArtifactSpec::new(
        ArtifactSource::remote("https://example.test/pkg.zip"),
        ArtifactFormat::Zip,
        sha256_hex(b"x"),
    );
    assert_eq!(spec.verification, VerificationPolicy::RequireDigest);
}

#[tokio::test]
async fn the_default_policy_rejects_a_blank_digest() {
    let root = temp_root();
    let artifact = artifact_file(root.path(), "pkg.bin", b"payload").await;
    let target = target_for(root.path(), "1.0.0");
    let spec = ArtifactSpec::new(
        ArtifactSource::local(&artifact),
        ArtifactFormat::Binary,
        "   ",
    )
    .with_binary_name("demo");

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("a blank digest under the default policy must be rejected");

    assert_eq!(error.code(), "plugin_artifact_hash_missing");
    assert!(!target.exists());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}

// -- unsigned policy: trusted-source gate -----------------------------------

#[tokio::test]
async fn unsigned_policy_rejects_a_local_source() {
    let root = temp_root();
    let artifact = artifact_file(root.path(), "pkg.bin", b"payload").await;
    let target = target_for(root.path(), "1.0.0");
    let spec = allow_unsigned(
        ArtifactSpec::new(ArtifactSource::local(&artifact), ArtifactFormat::Binary, "")
            .with_binary_name("demo"),
    );

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("a local file is not an authenticated transport");

    assert_eq!(error.code(), "plugin_artifact_insecure_source");
    assert!(!target.exists());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn unsigned_policy_rejects_plaintext_http_to_a_public_host() {
    let root = temp_root();
    let target = target_for(root.path(), "1.0.0");
    let spec = unsigned_remote("http://example.test/pkg.zip", ArtifactFormat::Zip);

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("plaintext HTTP to a public host is not a trusted source");

    assert_eq!(error.code(), "plugin_artifact_insecure_source");
    assert!(!target.exists());
}

// -- unsigned policy: the relaxed path still installs ----------------------

#[tokio::test]
async fn unsigned_policy_installs_from_a_loopback_registry() {
    let root = temp_root();
    let archive = zip_archive(&[
        ArchiveEntry::file("manifest.json", br#"{"name":"demo"}"#),
        ArchiveEntry::executable("bin/demo", b"#!/bin/sh\n"),
    ]);
    let body = archive.clone();
    let server = MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = unsigned_remote(server.url("pkg.zip"), ArtifactFormat::Zip);

    let installed = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect("an unsigned loopback artifact must install");

    assert_eq!(installed.bytes, archive.len() as u64);
    assert_eq!(
        installed.sha256,
        sha256_hex(&archive),
        "the actual digest is still recorded even when it was not enforced"
    );
    assert!(target.join("manifest.json").is_file());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        ["1.0.0".to_string()],
        "staging must not outlive a successful install"
    );
    assert_eq!(server.request_count(), 1);
}

#[tokio::test]
async fn unsigned_policy_still_honours_an_explicit_digest() {
    let root = temp_root();
    let body = zip_archive(&[ArchiveEntry::file("manifest.json", b"{}")]);
    let server = MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = allow_unsigned(ArtifactSpec::new(
        ArtifactSource::remote(server.url("pkg.zip")),
        ArtifactFormat::Zip,
        sha256_hex(b"some other bytes"),
    ));

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("an explicitly published digest is never waived");

    assert_eq!(error.code(), "plugin_artifact_hash_mismatch");
    assert!(!target.exists());
}

// -- unsigned policy: every safety rail still fires ------------------------

#[tokio::test]
async fn unsigned_policy_still_enforces_the_download_cap() {
    let root = temp_root();
    let body = vec![7_u8; 64 * 1024];
    let server = MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = allow_unsigned(
        ArtifactSpec::new(
            ArtifactSource::remote(server.url("pkg.bin")),
            ArtifactFormat::Binary,
            "",
        )
        .with_binary_name("demo"),
    );
    let options = ArtifactInstallOptions {
        max_download_bytes: 1024,
        ..ArtifactInstallOptions::default()
    };

    let error = installer_with(options)
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("the download cap must still apply when the digest is waived");

    assert_eq!(error.code(), "plugin_artifact_download_too_large");
    assert!(!target.exists());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn unsigned_policy_still_enforces_the_extraction_cap() {
    let root = temp_root();
    let body = zip_archive(&[ArchiveEntry::file("big.bin", vec![0_u8; 1024 * 1024])]);
    let server = MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = unsigned_remote(server.url("pkg.zip"), ArtifactFormat::Zip);
    let options = ArtifactInstallOptions {
        max_extracted_bytes: 1024,
        ..ArtifactInstallOptions::default()
    };

    let error = installer_with(options)
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("the extraction cap must still apply when the digest is waived");

    assert_eq!(error.code(), "plugin_artifact_extracted_too_large");
    assert!(!target.exists());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn unsigned_policy_still_enforces_the_entry_cap() {
    let root = temp_root();
    let body = zip_archive(&[
        ArchiveEntry::file("a.txt", b"a"),
        ArchiveEntry::file("b.txt", b"b"),
    ]);
    let server = MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
    let target = target_for(root.path(), "1.0.0");
    let spec = unsigned_remote(server.url("pkg.zip"), ArtifactFormat::Zip);
    let options = ArtifactInstallOptions {
        max_entries: 1,
        ..ArtifactInstallOptions::default()
    };

    let error = installer_with(options)
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("the entry cap must still apply when the digest is waived");

    assert_eq!(error.code(), "plugin_artifact_too_many_entries");
    assert!(!target.exists());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn unsigned_policy_still_screens_traversal_and_symlinks() {
    let cases: [(Vec<ArchiveEntry>, ArtifactFormat, &str); 2] = [
        (
            vec![ArchiveEntry::file("../../escape.txt", b"escape")],
            ArtifactFormat::Zip,
            "pkg.zip",
        ),
        (
            vec![ArchiveEntry::symlink("package/latest", "/etc/passwd")],
            ArtifactFormat::TarGz,
            "pkg.tar.gz",
        ),
    ];

    for (entries, format, name) in cases {
        let root = temp_root();
        let body = match format {
            ArtifactFormat::Zip => zip_archive(&entries),
            ArtifactFormat::TarGz => tar_gz_archive(&entries),
            ArtifactFormat::Binary => unreachable!("archive helper"),
        };
        let server =
            MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
        let target = target_for(root.path(), "1.0.0");
        let spec = unsigned_remote(server.url(name), format);

        let error = installer()
            .install(&spec, &target, ProgressReporter::none())
            .await
            .expect_err("a hostile archive must be rejected even without a digest");

        assert_eq!(error.code(), "plugin_artifact_unsafe_entry", "{name}");
        assert!(!target.exists());
        assert!(
            !root.path().join("escape.txt").exists(),
            "nothing may be written outside the target"
        );
        assert_eq!(
            entries_in(target.parent().expect("versions dir")),
            Vec::<String>::new()
        );
    }
}

#[tokio::test]
async fn unsigned_policy_still_runs_the_caller_verifier() {
    let root = temp_root();
    let body = zip_archive(&[ArchiveEntry::file("manifest.json", b"{}")]);
    let server = MockRegistryServer::start(move |_| MockReply::ok_without_etag(body.clone())).await;
    let target = target_for(root.path(), "1.0.0");
    let spec =
        unsigned_remote(server.url("pkg.zip"), ArtifactFormat::Zip).with_verifier(|payload| {
            if payload.join("required.txt").is_file() {
                Ok(())
            } else {
                Err("required.txt is missing".to_string())
            }
        });

    let error = installer()
        .install(&spec, &target, ProgressReporter::none())
        .await
        .expect_err("the caller verifier must still abort the install");

    assert_eq!(error.code(), "plugin_artifact_verification_failed");
    assert!(!target.exists());
    assert_eq!(
        entries_in(target.parent().expect("versions dir")),
        Vec::<String>::new()
    );
}
