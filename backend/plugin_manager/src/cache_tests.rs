use std::sync::Mutex;

use chrono::TimeZone;
use chrono::Utc;
use tempfile::TempDir;

use super::*;

/// Serializes tests that mutate process-wide environment variables so the suite
/// also stays correct under a plain `cargo test` (threads, not processes).
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn home() -> TempDir {
    TempDir::new().expect("temp home")
}

fn at(hour: u32) -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, hour, 0, 0).unwrap()
}

fn meta(etag: &str, fetched_at: chrono::DateTime<Utc>) -> RegistryCacheMeta {
    RegistryCacheMeta {
        url: "https://example.test/index.json".to_string(),
        etag: Some(etag.to_string()),
        fetched_at,
    }
}

#[tokio::test]
async fn cache_root_sits_under_the_home_cache_directory() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());

    assert_eq!(
        cache.root(),
        home.path().join("cache").join("plugin-registry")
    );
}

#[tokio::test]
async fn store_lays_out_body_and_metadata_per_namespace() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());

    cache
        .store(
            "com.assetiweave.market",
            b"{\"v\":1}",
            &meta("\"e1\"", at(1)),
        )
        .await
        .expect("store");

    let dir = home
        .path()
        .join("cache")
        .join("plugin-registry")
        .join("com.assetiweave.market");
    assert_eq!(
        std::fs::read(dir.join("document.bin")).expect("body"),
        b"{\"v\":1}"
    );
    let meta_raw = std::fs::read(dir.join("meta.json")).expect("meta");
    let stored: RegistryCacheMeta = serde_json::from_slice(&meta_raw).expect("meta is json");
    assert_eq!(stored.etag.as_deref(), Some("\"e1\""));
    assert_eq!(stored.fetched_at, at(1));
    assert_eq!(stored.url, "https://example.test/index.json");
}

#[tokio::test]
async fn load_round_trips_raw_bytes_and_metadata() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());
    let raw = vec![0x7b, 0xff, 0xfe, 0x7d];

    cache
        .store("com.assetiweave.market", &raw, &meta("\"e1\"", at(2)))
        .await
        .expect("store");
    let entry = cache
        .load("com.assetiweave.market")
        .await
        .expect("load")
        .expect("cached");

    assert_eq!(entry.bytes, raw);
    assert_eq!(entry.meta.etag.as_deref(), Some("\"e1\""));
    assert_eq!(entry.meta.fetched_at, at(2));
}

#[tokio::test]
async fn load_misses_when_namespace_was_never_cached() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());

    assert!(cache
        .load("com.assetiweave.market")
        .await
        .expect("load")
        .is_none());
}

#[tokio::test]
async fn document_without_metadata_is_not_a_cache_hit() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());
    cache
        .store("com.assetiweave.market", b"body", &meta("\"e1\"", at(1)))
        .await
        .expect("store");
    std::fs::remove_file(cache.meta_path("com.assetiweave.market")).expect("drop meta");

    assert!(cache
        .load("com.assetiweave.market")
        .await
        .expect("load")
        .is_none());
}

#[tokio::test]
async fn touch_refreshes_metadata_without_rewriting_the_body() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());
    cache
        .store(
            "com.assetiweave.market",
            b"frozen body",
            &meta("\"e1\"", at(1)),
        )
        .await
        .expect("store");
    let body_path = cache.document_path("com.assetiweave.market");
    let before = std::fs::metadata(&body_path)
        .expect("stat")
        .modified()
        .expect("mtime");

    cache
        .touch("com.assetiweave.market", at(5))
        .await
        .expect("touch");

    let entry = cache
        .load("com.assetiweave.market")
        .await
        .expect("load")
        .expect("cached");
    assert_eq!(entry.bytes, b"frozen body");
    assert_eq!(entry.meta.fetched_at, at(5));
    assert_eq!(entry.meta.etag.as_deref(), Some("\"e1\""));
    assert_eq!(
        std::fs::metadata(&body_path)
            .expect("stat")
            .modified()
            .expect("mtime"),
        before,
        "304 revalidation must not rewrite the cached body"
    );
}

#[tokio::test]
async fn touch_without_a_cached_copy_is_a_no_op() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());

    cache
        .touch("com.assetiweave.market", at(5))
        .await
        .expect("touch is tolerant");

    assert!(cache
        .load("com.assetiweave.market")
        .await
        .expect("load")
        .is_none());
}

#[tokio::test]
async fn store_replaces_a_previous_copy_wholesale() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());
    cache
        .store("com.assetiweave.market", b"short", &meta("\"v1\"", at(1)))
        .await
        .expect("first store");

    cache
        .store(
            "com.assetiweave.market",
            b"a much longer body",
            &meta("\"v2\"", at(3)),
        )
        .await
        .expect("second store");

    let entry = cache
        .load("com.assetiweave.market")
        .await
        .expect("load")
        .expect("cached");
    assert_eq!(entry.bytes, b"a much longer body");
    assert_eq!(entry.meta.etag.as_deref(), Some("\"v2\""));
}

#[tokio::test]
async fn invalid_namespace_is_rejected_before_any_disk_write() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());

    let error = cache
        .store("../escaped", b"body", &meta("\"e1\"", at(1)))
        .await
        .expect_err("traversal namespace must be rejected");

    assert!(matches!(error, RegistryError::InvalidNamespace { .. }));
    assert!(!home.path().join("cache").exists());
}

#[tokio::test]
async fn corrupt_metadata_surfaces_a_serialization_error() {
    let home = home();
    let cache = RegistryCache::at_home(home.path());
    cache
        .store("com.assetiweave.market", b"body", &meta("\"e1\"", at(1)))
        .await
        .expect("store");
    std::fs::write(cache.meta_path("com.assetiweave.market"), b"not json").expect("corrupt");

    let error = cache
        .load("com.assetiweave.market")
        .await
        .expect_err("corrupt metadata must not be silently dropped");

    assert!(matches!(error, RegistryError::Serialization { .. }));
}

#[tokio::test]
async fn from_env_honours_assetiweave_home() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let home = home();
    let previous = std::env::var_os("ASSETIWEAVE_HOME");
    std::env::set_var("ASSETIWEAVE_HOME", home.path());

    let cache = RegistryCache::from_env().expect("resolve from env");
    let root = cache.root().to_path_buf();

    match previous {
        Some(value) => std::env::set_var("ASSETIWEAVE_HOME", value),
        None => std::env::remove_var("ASSETIWEAVE_HOME"),
    }

    assert_eq!(
        root,
        home.path().join("cache").join("plugin-registry"),
        "cache must live inside $ASSETIWEAVE_HOME, never in ~/.assetiweave"
    );
}
