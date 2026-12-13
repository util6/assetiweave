use agent_contracts::DriverKind;

use super::*;

#[test]
fn bundled_manifest_exposes_offline_models_and_defaults() {
    let store = ModelManifestStore::bundled();
    for driver in [
        DriverKind::Codex,
        DriverKind::Claude,
        DriverKind::Antigravity,
    ] {
        let models = store.models(&driver);
        assert!(!models.is_empty(), "missing models for {driver}");
        assert!(models.iter().any(|model| model.is_default));
        let default = store.default_model(&driver).expect("default");
        assert!(models.iter().any(|model| model.slug == default));
    }
    assert!(store.updated_at().is_some());
}

#[test]
fn merge_keeps_fresh_models_first_and_fills_from_manifest() {
    let store = ModelManifestStore::bundled();
    let fresh = vec![
        crate::test_support::model("gpt-6-astra"),
        crate::test_support::model("custom-fast"),
    ];
    let merged = store.merge_models(&DriverKind::Codex, fresh);
    assert_eq!(merged[0].slug, "gpt-6-astra");
    assert_eq!(merged[1].slug, "custom-fast");
    assert!(merged.iter().any(|model| model.slug == "gpt-6-sol"));
    let slugs: Vec<_> = merged.iter().map(|model| model.slug.as_str()).collect();
    let unique: std::collections::HashSet<_> = slugs.iter().collect();
    assert_eq!(unique.len(), slugs.len());
}

#[test]
fn enrich_models_only_hydrates_existing_slugs_without_injecting_static_entries() {
    let store = ModelManifestStore::bundled();
    let mut sparse = crate::test_support::model("gpt-6-astra");
    sparse.name = "gpt-6-astra".to_string();
    sparse.badge = None;
    sparse.context_window = None;
    let custom = crate::test_support::model("custom-probed");

    let enriched = store.enrich_models(&DriverKind::Codex, vec![sparse, custom]);
    assert_eq!(enriched.len(), 2);
    assert_eq!(enriched[0].slug, "gpt-6-astra");
    assert_ne!(enriched[0].name, "gpt-6-astra");
    assert!(enriched[0].context_window.is_some());
    assert_eq!(enriched[1].slug, "custom-probed");
    assert!(!enriched.iter().any(|model| model.slug == "gpt-6-sol"));

    assert!(store
        .enrich_models(&DriverKind::Codex, Vec::new())
        .is_empty());
}

#[test]
fn rejects_duplicate_slugs_and_incompatible_app_versions() {
    let duplicate = r#"{
        "version": 1,
        "providers": {
            "codex": { "models": [
                {"slug": "a", "name": "A"},
                {"slug": "a", "name": "A again"}
            ]}
        }
    }"#;
    assert!(ModelManifestStore::from_json(duplicate, "0.7.0").is_err());

    let too_new = r#"{
        "version": 1,
        "minimumAppVersion": "99.0.0",
        "providers": {}
    }"#;
    assert!(ModelManifestStore::from_json(too_new, "0.7.0").is_err());
}

#[test]
fn disk_cache_only_overrides_bundled_manifest_when_newer() {
    let dir = tempfile::tempdir().expect("temp dir");
    let cache = dir.path().join("model-manifest.json");
    let older = r#"{
        "version": 1,
        "updatedAt": "2020-01-01T00:00:00Z",
        "providers": {"codex": {"models": [{"slug": "old-model", "name": "Old"}]}}
    }"#;
    std::fs::write(&cache, older).expect("write");
    let store = ModelManifestStore::new(Some(&cache));
    assert!(store
        .models(&DriverKind::Codex)
        .iter()
        .any(|model| model.slug == "gpt-6-astra"));

    let newer = r#"{
        "version": 1,
        "updatedAt": "2099-01-01T00:00:00Z",
        "providers": {"codex": {"models": [{"slug": "new-model", "name": "New"}]}}
    }"#;
    std::fs::write(&cache, newer).expect("write");
    let store = ModelManifestStore::new(Some(&cache));
    assert_eq!(store.models(&DriverKind::Codex)[0].slug, "new-model");
}
