use super::*;
use crate::backend::domain::conversations::pricing::RemoteReferenceEntry;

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
