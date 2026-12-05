use std::path::Path;

use tempfile::TempDir;

use super::*;
use crate::artifact::{ArtifactFormat, ArtifactInstallOptions};

fn temp_root() -> TempDir {
    TempDir::new().expect("temp root")
}

fn spec(source: ArtifactSource) -> ArtifactSpec {
    ArtifactSpec::new(source, ArtifactFormat::Binary, "a".repeat(64))
}

#[test]
fn https_urls_are_accepted() {
    assert!(validate_remote_url("https://example.test/pkg.zip").is_ok());
    assert!(validate_remote_url("https://example.test:8443/pkg.zip").is_ok());
}

#[test]
fn loopback_http_urls_are_accepted_for_local_mirrors() {
    for url in [
        "http://127.0.0.1:8080/pkg.zip",
        "http://localhost/pkg.zip",
        "http://[::1]:9000/pkg.zip",
    ] {
        assert!(validate_remote_url(url).is_ok(), "{url} should be allowed");
    }
}

#[test]
fn plaintext_http_to_a_public_host_is_rejected() {
    for url in [
        "http://example.test/pkg.zip",
        "http://127.0.0.1.evil.test/pkg.zip",
        "ftp://example.test/pkg.zip",
        "file:///etc/passwd",
    ] {
        let error = validate_remote_url(url).expect_err("must be rejected");
        assert_eq!(error.code(), "plugin_artifact_insecure_source", "{url}");
    }
}

#[tokio::test]
async fn a_missing_local_artifact_is_reported_as_a_source_miss() {
    let root = temp_root();
    let destination = root.path().join("artifact");
    let spec = spec(ArtifactSource::local(root.path().join("absent.zip")));

    let error = acquire(
        &reqwest::Client::new(),
        &spec,
        &destination,
        Some(&"a".repeat(64)),
        &ArtifactInstallOptions::default(),
        &ProgressReporter::none(),
    )
    .await
    .expect_err("missing source");

    assert_eq!(error.code(), "plugin_artifact_source_not_found");
    assert!(!destination.exists());
}

#[tokio::test]
async fn a_local_artifact_is_streamed_and_hashed_in_one_pass() {
    let root = temp_root();
    let payload = vec![3_u8; 128 * 1024];
    let artifact = root.path().join("plugin");
    tokio::fs::write(&artifact, &payload).await.expect("write");
    let destination = root.path().join("artifact");
    let expected = crate::test_support::sha256_hex(&payload);

    let acquired = acquire(
        &reqwest::Client::new(),
        &spec(ArtifactSource::local(&artifact)),
        &destination,
        Some(&expected),
        &ArtifactInstallOptions::default(),
        &ProgressReporter::none(),
    )
    .await
    .expect("acquire");

    assert_eq!(acquired.bytes, payload.len() as u64);
    assert_eq!(acquired.sha256, expected);
    assert_eq!(
        tokio::fs::read(&destination).await.expect("read"),
        payload,
        "the artifact must be byte for byte"
    );
}

#[tokio::test]
async fn a_mismatching_digest_deletes_the_failed_download() {
    let root = temp_root();
    let artifact = root.path().join("plugin");
    tokio::fs::write(&artifact, b"payload")
        .await
        .expect("write");
    let destination = root.path().join("artifact");

    let error = acquire(
        &reqwest::Client::new(),
        &spec(ArtifactSource::local(&artifact)),
        &destination,
        Some(&"b".repeat(64)),
        &ArtifactInstallOptions::default(),
        &ProgressReporter::none(),
    )
    .await
    .expect_err("digest mismatch");

    assert_eq!(error.code(), "plugin_artifact_hash_mismatch");
    assert!(
        !Path::new(&destination).exists(),
        "the unverified bytes must not survive"
    );
}
