use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use super::*;
use crate::test_support::temp_home;

/// The crate manifest, used as the single source of truth for dependency bounds.
const MANIFEST: &str = include_str!("../Cargo.toml");

/// Serializes tests that mutate process-wide environment variables.
static ENV_LOCK: Mutex<()> = Mutex::new(());

fn source_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Implementation sources only: `*_tests.rs` files legitimately use `std::fs`.
fn implementation_sources() -> Vec<(PathBuf, String)> {
    let mut sources = Vec::new();
    let entries = std::fs::read_dir(source_dir()).expect("read src");
    for entry in entries {
        let path = entry.expect("dir entry").path();
        let is_implementation = path.extension().is_some_and(|ext| ext == "rs")
            && !path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with("_tests.rs"));
        if is_implementation {
            let source = std::fs::read_to_string(&path).expect("read source");
            sources.push((path, source));
        }
    }
    assert!(!sources.is_empty(), "no implementation sources discovered");
    sources
}

#[test]
fn manifest_stays_free_of_database_and_business_crates() {
    for forbidden in [
        "sqlx",
        "rusqlite",
        "libsqlite3-sys",
        "asset_core",
        "agent_providers",
        "agent_engine",
        "agent_contracts",
        "tauri",
    ] {
        assert!(
            !MANIFEST.contains(forbidden),
            "plugin_manager must stay below every business crate (ADR-0024); found `{forbidden}`"
        );
    }
}

#[test]
fn manifest_declares_no_blocking_http_surface() {
    assert!(
        !MANIFEST.contains("blocking"),
        "reqwest::blocking must never be enabled for this crate"
    );
}

#[test]
fn implementation_sources_are_async_only() {
    // Built at runtime so this very file cannot match itself.
    let blocking_api = concat!("reqwest::block", "ing");
    for (path, source) in implementation_sources() {
        assert!(
            !source.contains(blocking_api),
            "{} must not use the blocking HTTP client",
            path.display()
        );
        assert!(
            !source.contains("std::fs::"),
            "{} must use tokio::fs instead of blocking std::fs",
            path.display()
        );
    }
}

#[test]
fn default_config_is_bounded() {
    let config = RegistryClientConfig::default();

    assert!(config.max_document_bytes > 0);
    assert!(
        config.max_document_bytes <= 64 * 1024 * 1024,
        "byte cap must stay sane"
    );
    assert!(config.request_timeout <= Duration::from_secs(60));
    assert!((1..=10).contains(&config.max_redirects));
    assert!(config.user_agent.contains("AssetIWeave"));
}

#[test]
fn remote_sources_are_recognised_by_scheme() {
    assert!(is_remote_source("https://example.test/index.json"));
    assert!(is_remote_source("http://127.0.0.1:8080/index.json"));
    assert!(!is_remote_source("/tmp/registry/index.json"));
    assert!(!is_remote_source("./builtin-assets"));
}

#[tokio::test]
async fn client_from_env_roots_the_cache_at_assetiweave_home() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let home = temp_home();
    let previous = std::env::var_os("ASSETIWEAVE_HOME");
    std::env::set_var("ASSETIWEAVE_HOME", home.path());

    let client = RegistryClient::from_env().expect("client from env");
    let root = client.cache().root().to_path_buf();

    match previous {
        Some(value) => std::env::set_var("ASSETIWEAVE_HOME", value),
        None => std::env::remove_var("ASSETIWEAVE_HOME"),
    }

    assert_eq!(
        root,
        home.path().join("cache").join("plugin-registry"),
        "the client must never fall back to the real ~/.assetiweave under test"
    );
}
