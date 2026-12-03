use super::mock::{sample_history, sample_index, unreachable_url, MockRegistry};
use super::*;

fn temp_home(tag: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-registry-{tag}-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create registry test home");
    root
}

#[test]
fn namespaces_are_stable_per_source_and_safe_path_segments() {
    let first = catalog_namespace(INDEX_NAMESPACE, "https://example.test/index.json");
    let same = catalog_namespace(INDEX_NAMESPACE, "https://example.test/index.json");
    let other = catalog_namespace(INDEX_NAMESPACE, "https://example.test/other.json");
    assert_eq!(
        first, same,
        "the same source must always map to one cache slot"
    );
    assert_ne!(
        first, other,
        "two sources must never share an ETag cache slot"
    );

    let history = catalog_namespace(HISTORY_NAMESPACE, "https://example.test/history/a.json");
    assert_ne!(
        first, history,
        "the index and a history document must not share a cache slot"
    );
    for namespace in [&first, &other, &history] {
        assert!(namespace.len() <= 128, "namespace {namespace} is too long");
        assert!(namespace
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.')));
        assert!(namespace.starts_with("conversation-adapters-"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_document_revalidates_with_etag_and_survives_offline() {
    let home = temp_home("offline-cache");
    let index = sample_index(&[("com.example.alpha", "alpha", "1.0.0")]);
    let history = sample_history("com.example.alpha", "alpha", "1.0.0");
    let mut server = MockRegistry::start(&[
        ("index.json", index.as_str()),
        ("history/com.example.alpha.json", history.as_str()),
    ]);
    let source = server.url("index.json");
    let namespace = catalog_namespace(INDEX_NAMESPACE, &source);
    let client = registry_client(&home).expect("build registry client");

    let first = fetch_catalog_document(&client, &namespace, &source)
        .await
        .expect("first fetch");
    assert_eq!(first.text, index);
    assert!(first.etag.is_some(), "the ETag must be preserved");
    assert_eq!(first.origin, RegistryDocumentOrigin::Remote);

    let second = fetch_catalog_document(&client, &namespace, &source)
        .await
        .expect("revalidating fetch");
    assert_eq!(second.text, index);
    assert_eq!(second.origin, RegistryDocumentOrigin::RemoteNotModified);
    assert!(
        server.requests().last().is_some_and(|request| request
            .if_none_match
            .as_deref()
            .is_some_and(|etag| !etag.is_empty())),
        "a cached ETag must be revalidated, not re-downloaded blindly"
    );

    server.shutdown();
    let offline = fetch_catalog_document(&client, &namespace, &source)
        .await
        .expect("cached document after the registry went offline");
    assert_eq!(offline.text, index);
    assert_eq!(offline.origin, RegistryDocumentOrigin::CachedAfterFailure);

    let _ = std::fs::remove_dir_all(home);
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_without_cache_is_an_actionable_error() {
    let home = temp_home("offline-miss");
    let source = unreachable_url("index.json");
    let client = registry_client(&home).expect("build registry client");

    let error = fetch_catalog_document(
        &client,
        &catalog_namespace(INDEX_NAMESPACE, &source),
        &source,
    )
    .await
    .expect_err("offline without a cache must fail, never fabricate a catalog");

    assert_eq!(error.code(), "plugin_registry_offline_without_cache");
    let message = error.to_string();
    assert!(
        message.contains("no cached copy"),
        "message must name the missing cache: {message}"
    );
    let view = error.view();
    let hint = view
        .details
        .as_deref()
        .and_then(|details| details.get("recovery_hint"))
        .and_then(|hint| hint.as_str())
        .unwrap_or_default();
    assert!(
        hint.contains("--source-dir"),
        "the offline hint must point at local import: {hint}"
    );
    assert!(view.retryable, "an offline miss is retryable");

    let _ = std::fs::remove_dir_all(home);
}
