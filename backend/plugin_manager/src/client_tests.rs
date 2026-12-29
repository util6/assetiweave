use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use tempfile::TempDir;

use super::*;
use crate::test_support::{temp_home, unreachable_url, MockRegistryServer, MockReply};

const NAMESPACE: &str = "com.assetiweave.market";
const EPOCH_2020: (i32, u32, u32) = (2020, 1, 1);

fn seeded_at() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(EPOCH_2020.0, EPOCH_2020.1, EPOCH_2020.2, 0, 0, 0)
        .unwrap()
}

fn client(home: &TempDir) -> RegistryClient {
    RegistryClient::new(RegistryCache::at_home(home.path())).expect("client")
}

fn client_with(home: &TempDir, config: RegistryClientConfig) -> RegistryClient {
    RegistryClient::with_config(RegistryCache::at_home(home.path()), config).expect("client")
}

fn namespace_dir(home: &TempDir) -> std::path::PathBuf {
    home.path()
        .join("cache")
        .join("plugin-registry")
        .join(NAMESPACE)
}

async fn seed_cache(home: &TempDir, body: &[u8], etag: &str, url: &str) {
    RegistryCache::at_home(home.path())
        .store(
            NAMESPACE,
            body,
            &RegistryCacheMeta {
                url: url.to_string(),
                etag: Some(etag.to_string()),
                fetched_at: seeded_at(),
            },
        )
        .await
        .expect("seed cache");
}

#[tokio::test]
async fn downloads_and_caches_the_registry_document() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::ok("{\"schema\":2}", "\"v1\"")).await;

    let document = client(&home)
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect("fetch");

    assert_eq!(document.bytes(), b"{\"schema\":2}");
    assert_eq!(document.etag(), Some("\"v1\""));
    assert_eq!(document.origin(), RegistryDocumentOrigin::Remote);
    assert_eq!(document.cached_at(), None);

    let dir = namespace_dir(&home);
    assert_eq!(
        std::fs::read(dir.join("document.bin")).expect("body"),
        b"{\"schema\":2}"
    );
    let meta: RegistryCacheMeta =
        serde_json::from_slice(&std::fs::read(dir.join("meta.json")).expect("meta")).expect("json");
    assert_eq!(meta.etag.as_deref(), Some("\"v1\""));
    assert_eq!(meta.url, server.url("index.json"));
    assert!(meta.fetched_at <= Utc::now());
}

#[test]
fn loopback_http_url_bypasses_system_proxy_only_for_local_hosts() {
    assert!(is_loopback_http_url("http://127.0.0.1:8080/index.json"));
    assert!(is_loopback_http_url("http://localhost:3000/index.json"));
    assert!(is_loopback_http_url("http://[::1]:9000/index.json"));
    assert!(!is_loopback_http_url("https://example.com/index.json"));
    assert!(!is_loopback_http_url("not-a-url"));
}

#[tokio::test]
async fn revalidation_reuses_the_cached_body_and_refreshes_the_timestamp() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::not_modified()).await;
    seed_cache(&home, b"cached body", "\"v1\"", &server.url("index.json")).await;
    let body_path = RegistryCache::at_home(home.path()).document_path(NAMESPACE);
    let body_mtime = std::fs::metadata(&body_path)
        .expect("stat")
        .modified()
        .expect("mtime");

    let document = client(&home)
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect("fetch");

    assert_eq!(document.bytes(), b"cached body");
    assert_eq!(document.etag(), Some("\"v1\""));
    assert_eq!(document.origin(), RegistryDocumentOrigin::RemoteNotModified);
    assert_eq!(document.cached_at(), Some(document.fetched_at()));
    assert!(
        document.fetched_at() > seeded_at(),
        "a 304 must refresh the recorded fetch time"
    );

    let request = server.requests().remove(0);
    assert_eq!(request.if_none_match.as_deref(), Some("\"v1\""));
    assert_eq!(
        std::fs::metadata(&body_path)
            .expect("stat")
            .modified()
            .expect("mtime"),
        body_mtime,
        "a 304 must not rewrite the cached body"
    );
}

#[tokio::test]
async fn revalidation_without_a_cached_copy_is_rejected() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::not_modified()).await;

    let error = client(&home)
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect_err("304 without cache cannot be served");

    assert!(matches!(error, RegistryError::UnexpectedNotModified { .. }));
}

#[tokio::test]
async fn unreachable_registry_falls_back_to_the_cached_copy() {
    let home = temp_home();
    seed_cache(
        &home,
        b"cached body",
        "\"v1\"",
        "https://example.test/index.json",
    )
    .await;

    let document = client(&home)
        .fetch(NAMESPACE, &unreachable_url())
        .await
        .expect("offline reuse");

    assert_eq!(document.bytes(), b"cached body");
    assert_eq!(
        document.origin(),
        RegistryDocumentOrigin::CachedAfterFailure
    );
    assert_eq!(document.cached_at(), Some(seeded_at()));
    assert_eq!(document.etag(), Some("\"v1\""));
}

#[tokio::test]
async fn unreachable_registry_without_cache_reports_offline() {
    let home = temp_home();

    let error = client(&home)
        .fetch(NAMESPACE, &unreachable_url())
        .await
        .expect_err("no cache means no document");

    assert!(matches!(error, RegistryError::OfflineWithoutCache { .. }));
    assert!(error.is_offline());
    assert_eq!(error.code(), "plugin_registry_offline_without_cache");
    assert!(
        !namespace_dir(&home).exists(),
        "no document may be fabricated for the caller"
    );
}

#[tokio::test]
async fn binary_documents_are_stored_byte_for_byte() {
    let home = temp_home();
    let raw = vec![0x1f, 0x8b, 0x00, 0xff, 0xfe, 0x0a];
    let served = raw.clone();
    let server =
        MockRegistryServer::start(move |_| MockReply::ok_without_etag(served.clone())).await;

    let document = client(&home)
        .fetch(NAMESPACE, &server.url("index.bin"))
        .await
        .expect("fetch");

    assert_eq!(document.bytes(), raw.as_slice());
    assert_eq!(
        std::fs::read(namespace_dir(&home).join("document.bin")).expect("body"),
        raw,
        "the substrate must not transcode the document"
    );
}

#[tokio::test]
async fn server_error_status_is_reported_and_caches_nothing() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::status(500)).await;

    let error = client(&home)
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect_err("500 is not a document");

    match error {
        RegistryError::HttpStatus { status, .. } => assert_eq!(status, 500),
        other => panic!("expected HttpStatus, got {other:?}"),
    }
    assert!(!namespace_dir(&home).exists());
}

#[tokio::test]
async fn request_times_out_within_the_configured_budget() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::Stall).await;
    let client = client_with(
        &home,
        RegistryClientConfig {
            request_timeout: Duration::from_millis(300),
            ..RegistryClientConfig::default()
        },
    );

    let started = Instant::now();
    let error = client
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect_err("a stalled server must not hang the caller");
    let elapsed = started.elapsed();

    assert!(
        matches!(error, RegistryError::OfflineWithoutCache { .. }),
        "a timed-out request with no cache is an offline miss, got {error:?}"
    );
    assert!(
        elapsed < Duration::from_secs(10),
        "timeout budget was ignored: {elapsed:?}"
    );
}

#[tokio::test]
async fn timed_out_request_falls_back_to_the_cached_copy() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::Stall).await;
    seed_cache(&home, b"cached body", "\"v1\"", &server.url("index.json")).await;
    let client = client_with(
        &home,
        RegistryClientConfig {
            request_timeout: Duration::from_millis(300),
            ..RegistryClientConfig::default()
        },
    );

    let document = client
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect("offline reuse after timeout");

    assert_eq!(document.bytes(), b"cached body");
    assert_eq!(
        document.origin(),
        RegistryDocumentOrigin::CachedAfterFailure
    );
    assert_eq!(document.cached_at(), Some(seeded_at()));
}

#[tokio::test]
async fn oversized_document_is_rejected() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::ok_without_etag(vec![b'x'; 4096])).await;
    let client = client_with(
        &home,
        RegistryClientConfig {
            max_document_bytes: 1024,
            ..RegistryClientConfig::default()
        },
    );

    let error = client
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect_err("body over the cap must be rejected");

    match error {
        RegistryError::DocumentTooLarge { limit, .. } => assert_eq!(limit, 1024),
        other => panic!("expected DocumentTooLarge, got {other:?}"),
    }
    assert!(!namespace_dir(&home).exists());
}

#[tokio::test]
async fn redirects_are_followed_to_the_final_document() {
    let home = temp_home();
    let server = MockRegistryServer::start(|request| {
        if request.path == "/old.json" {
            MockReply::Redirect {
                location: "/new.json".to_string(),
            }
        } else {
            MockReply::ok("{\"moved\":true}", "\"v2\"")
        }
    })
    .await;

    let document = client(&home)
        .fetch(NAMESPACE, &server.url("old.json"))
        .await
        .expect("fetch through redirect");

    assert_eq!(document.bytes(), b"{\"moved\":true}");
    assert_eq!(document.etag(), Some("\"v2\""));
    assert_eq!(server.request_count(), 2);
}

#[tokio::test]
async fn local_directory_source_reads_from_disk_without_any_request() {
    let home = temp_home();
    let source = temp_home();
    std::fs::write(source.path().join("index.json"), b"{\"local\":true}").expect("write");
    let server = MockRegistryServer::start(|_| MockReply::ok("remote body", "\"v1\"")).await;

    let document = client(&home)
        .fetch(NAMESPACE, source.path().to_str().expect("utf8 path"))
        .await
        .expect("local read");

    assert_eq!(document.bytes(), b"{\"local\":true}");
    assert_eq!(document.origin(), RegistryDocumentOrigin::LocalDirectory);
    assert_eq!(document.etag(), None);
    assert_eq!(document.cached_at(), None);
    assert_eq!(server.request_count(), 0, "local mode must stay offline");
    assert!(
        !namespace_dir(&home).exists(),
        "local mode must not write the registry cache"
    );
}

#[tokio::test]
async fn local_file_source_is_read_directly() {
    let home = temp_home();
    let source = temp_home();
    let path = source.path().join("registry.json");
    std::fs::write(&path, b"[1,2,3]").expect("write");

    let document = client(&home)
        .fetch(NAMESPACE, path.to_str().expect("utf8 path"))
        .await
        .expect("local read");

    assert_eq!(document.bytes(), b"[1,2,3]");
    assert_eq!(document.origin(), RegistryDocumentOrigin::LocalDirectory);
}

#[tokio::test]
async fn missing_local_source_is_reported() {
    let home = temp_home();
    let source = temp_home();

    let error = client(&home)
        .fetch(
            NAMESPACE,
            source
                .path()
                .join("absent.json")
                .to_str()
                .expect("utf8 path"),
        )
        .await
        .expect_err("missing local source");

    assert!(matches!(error, RegistryError::LocalSourceNotFound { .. }));
}

#[tokio::test]
async fn invalid_namespace_never_reaches_the_network() {
    let home = temp_home();
    let server = MockRegistryServer::start(|_| MockReply::ok("body", "\"v1\"")).await;

    let error = client(&home)
        .fetch("../escaped", &server.url("index.json"))
        .await
        .expect_err("traversal namespace");

    assert!(matches!(error, RegistryError::InvalidNamespace { .. }));
    assert_eq!(server.request_count(), 0);
}

#[tokio::test]
async fn request_retries_on_timeout_and_succeeds_on_subsequent_attempt() {
    let home = temp_home();
    let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = {
        let attempts = attempts.clone();
        MockRegistryServer::start(move |_| {
            let n = attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if n == 0 {
                MockReply::Stall
            } else {
                MockReply::ok("{\"recovered\":true}", "\"v2\"")
            }
        })
        .await
    };
    let client = client_with(
        &home,
        RegistryClientConfig {
            request_timeout: Duration::from_millis(200),
            max_retries: 2,
            retry_delay: Duration::from_millis(20),
            ..RegistryClientConfig::default()
        },
    );

    let document = client
        .fetch(NAMESPACE, &server.url("index.json"))
        .await
        .expect("second attempt should recover after initial timeout");

    assert_eq!(document.bytes(), b"{\"recovered\":true}");
    assert_eq!(document.origin(), RegistryDocumentOrigin::Remote);
    assert_eq!(server.request_count(), 2);
}
