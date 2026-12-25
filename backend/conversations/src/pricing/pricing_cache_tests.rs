use super::*;
use crate::pricing::pricing::RemoteReferenceEntry;

fn temp_db_path() -> PathBuf {
    std::env::temp_dir()
        .join(format!(
            "assetiweave-pricing-cache-{}",
            uuid::Uuid::new_v4()
        ))
        .join("app.sqlite")
}

fn sample_entry() -> RemoteReferenceEntry {
    RemoteReferenceEntry {
        base_model_id: "gpt-4o".to_string(),
        provider: "openai".to_string(),
        raw_currency: "USD".to_string(),
        raw_input_per_million: 2.5,
        raw_cache_read_per_million: 0.25,
        raw_cache_write_per_million: 2.5,
        raw_reasoning_per_million: 10.0,
        raw_output_per_million: 10.0,
    }
}

#[test]
fn missing_file_degrades_to_empty_cache() {
    let cache = PricingCache::for_db_path(&temp_db_path());
    let loaded = cache.load();
    assert!(loaded.entries.is_empty());
    assert!(loaded.fetched_at().is_none());
    assert!(!loaded.is_within_cooldown(Utc::now(), Duration::seconds(3600)));
}

#[test]
fn atomic_save_round_trips_and_leaves_no_tmp_file() {
    let db_path = temp_db_path();
    let cache = PricingCache::for_db_path(&db_path);
    let catalog = RemoteReferenceCatalog {
        schema_version: PRICING_CACHE_SCHEMA_VERSION,
        channel: "litellm".to_string(),
        catalog_version: "litellm-test".to_string(),
        fetched_at: Utc::now().to_rfc3339(),
        entries: vec![sample_entry()],
    };

    cache.save_atomic(&catalog).expect("save cache");

    assert!(cache.path().exists(), "cache file must exist");
    assert!(
        !cache.path().with_extension("json.tmp").exists(),
        "temporary file must be renamed away"
    );

    let loaded = cache.load();
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0].base_model_id, "gpt-4o");
    assert!(loaded.fetched_at().is_some());
    assert_eq!(loaded.channel, "litellm");
}

#[test]
fn corrupt_file_degrades_to_empty_cache() {
    let db_path = temp_db_path();
    let cache = PricingCache::for_db_path(&db_path);
    fs::create_dir_all(cache.path().parent().unwrap()).unwrap();
    fs::write(cache.path(), b"{ not valid json").unwrap();

    let loaded = cache.load();
    assert!(loaded.entries.is_empty());
    assert!(loaded.fetched_at().is_none());
}

#[test]
fn cooldown_follows_fetched_at() {
    let fresh = RemoteReferenceCatalog {
        fetched_at: Utc::now().to_rfc3339(),
        ..Default::default()
    };
    assert!(fresh.is_within_cooldown(Utc::now(), Duration::seconds(PRICING_CACHE_COOLDOWN_SECS)));

    let stale = RemoteReferenceCatalog {
        fetched_at: (Utc::now() - Duration::seconds(PRICING_CACHE_COOLDOWN_SECS + 1)).to_rfc3339(),
        ..Default::default()
    };
    assert!(!stale.is_within_cooldown(Utc::now(), Duration::seconds(PRICING_CACHE_COOLDOWN_SECS)));

    let empty = RemoteReferenceCatalog::default();
    assert!(!empty.is_within_cooldown(Utc::now(), Duration::seconds(PRICING_CACHE_COOLDOWN_SECS)));
}

#[test]
fn source_scoped_caches_are_isolated_from_default_and_each_other() {
    let db_path = temp_db_path();
    let default_cache = PricingCache::for_db_path(&db_path);
    let custom_a =
        PricingCatalogSource::resolve(None, None, Some("https://mirror-a.example/pricing.json"));
    let custom_b =
        PricingCatalogSource::resolve(None, None, Some("https://mirror-b.example/pricing.json"));
    let cache_a = PricingCache::for_db_path_and_source(&db_path, &custom_a);
    let cache_b = PricingCache::for_db_path_and_source(&db_path, &custom_b);

    assert_ne!(default_cache.path(), cache_a.path());
    assert_ne!(cache_a.path(), cache_b.path());
    assert!(default_cache
        .path()
        .ends_with("remote_reference_catalog.json"));

    let outcome_a = crate::pricing::pricing_fetcher::TieredFetchOutcome {
        channel: crate::pricing::pricing_fetcher::PricingSourceChannel::Custom,
        entries: vec![sample_entry()],
        rate: 7.25,
        catalog_version: "custom-a".to_string(),
        downgraded: false,
        warning: None,
    };
    cache_a
        .record_fetch_outcome(&outcome_a, "2026-12-16T00:00:00Z")
        .expect("record custom A");

    assert_eq!(cache_a.load().entries.len(), 1);
    assert!(default_cache.load().entries.is_empty());
    assert!(cache_b.load().entries.is_empty());
}

#[test]
fn record_fetch_outcome_preserves_entries_on_downgrade_and_updates_cooldown() {
    use crate::pricing::pricing_fetcher::{PricingSourceChannel, TieredFetchOutcome};

    let db_path = temp_db_path();
    let cache = PricingCache::for_db_path(&db_path);

    let fresh = TieredFetchOutcome {
        channel: PricingSourceChannel::Custom,
        entries: vec![sample_entry()],
        rate: 7.25,
        catalog_version: "custom-v1".to_string(),
        downgraded: false,
        warning: None,
    };
    cache
        .record_fetch_outcome(&fresh, "2026-12-16T00:00:00Z")
        .expect("record fresh outcome");

    let downgraded = TieredFetchOutcome {
        channel: PricingSourceChannel::Bundled,
        entries: Vec::new(),
        rate: 7.25,
        catalog_version: "bundled".to_string(),
        downgraded: true,
        warning: Some("network error".to_string()),
    };
    cache
        .record_fetch_outcome(&downgraded, "2026-12-16T01:00:00Z")
        .expect("record downgraded outcome");

    let loaded = cache.load();
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.channel, "custom");
    assert_eq!(loaded.catalog_version, "custom-v1");
    assert_eq!(loaded.fetched_at, "2026-12-16T01:00:00Z");
}

#[test]
fn outdated_schema_version_cache_is_invalidated_on_load() {
    let legacy = RemoteReferenceCatalog {
        schema_version: 1,
        channel: "litellm".to_string(),
        catalog_version: "litellm-old".to_string(),
        fetched_at: Utc::now().to_rfc3339(),
        entries: vec![RemoteReferenceEntry {
            base_model_id: "deepseek-chat".to_string(),
            provider: "deepseek".to_string(),
            raw_currency: "CNY".to_string(),
            raw_input_per_million: 0.28,
            raw_output_per_million: 0.42,
            ..Default::default()
        }],
    };

    // (a) Disk file with schema_version 1 written directly is invalidated on load.
    let disk_cache = PricingCache::for_db_path(&temp_db_path());
    fs::create_dir_all(disk_cache.path().parent().unwrap()).unwrap();
    fs::write(
        disk_cache.path(),
        serde_json::to_vec_pretty(&legacy).expect("serialize legacy"),
    )
    .expect("write legacy schema v1 file");
    let loaded_disk = disk_cache.load();
    assert!(
        loaded_disk.entries.is_empty(),
        "disk schema v1 must be invalidated"
    );
    assert!(loaded_disk.fetched_at().is_none());

    // (b) save_atomic with schema_version 1 must not pollute process_cache().
    let cache = PricingCache::for_db_path(&temp_db_path());
    cache.save_atomic(&legacy).expect("write legacy schema v1");
    let loaded = cache.load();
    assert!(loaded.entries.is_empty(), "schema v1 must be invalidated");
    assert!(loaded.fetched_at().is_none());
}

#[test]
fn concurrent_atomic_saves_never_corrupt_or_fail() {
    let db_path = temp_db_path();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let path = db_path.clone();
            std::thread::spawn(move || {
                let cache = PricingCache::for_db_path(&path);
                for round in 0..10 {
                    let catalog = RemoteReferenceCatalog {
                        schema_version: PRICING_CACHE_SCHEMA_VERSION,
                        channel: format!("worker-{i}"),
                        catalog_version: format!("v-{i}-{round}"),
                        fetched_at: Utc::now().to_rfc3339(),
                        entries: vec![sample_entry()],
                    };
                    cache
                        .save_atomic(&catalog)
                        .expect("concurrent save_atomic must succeed");
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("worker panicked");
    }

    let cache = PricingCache::for_db_path(&db_path);
    let loaded = cache.load();
    assert_eq!(loaded.entries.len(), 1);
    let leftovers: Vec<_> = fs::read_dir(cache.path().parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "no stray .tmp files: {leftovers:?}");
}
