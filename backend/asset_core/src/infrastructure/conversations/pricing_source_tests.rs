use super::*;

#[test]
fn resolve_follows_explicit_env_database_default_precedence() {
    let explicit = PricingCatalogSource::resolve(
        Some("  https://explicit.example/prices.json  "),
        Some("https://env.example/prices.json"),
        Some("https://db.example/prices.json"),
    );
    assert_eq!(explicit.origin, PricingCatalogSourceOrigin::Explicit);
    assert_eq!(explicit.source, "https://explicit.example/prices.json");

    let env = PricingCatalogSource::resolve(
        Some("   "),
        Some("https://env.example/prices.json"),
        Some("https://db.example/prices.json"),
    );
    assert_eq!(env.origin, PricingCatalogSourceOrigin::Environment);
    assert_eq!(env.source, "https://env.example/prices.json");

    let db = PricingCatalogSource::resolve(None, Some(""), Some("https://db.example/prices.json"));
    assert_eq!(db.origin, PricingCatalogSourceOrigin::Database);
    assert_eq!(db.source, "https://db.example/prices.json");

    let default = PricingCatalogSource::resolve(None, None, Some("  "));
    assert_eq!(default.origin, PricingCatalogSourceOrigin::Default);
    assert!(default.is_default());
    assert_eq!(default.source, LITELLM_PRIMARY_URL);
}

#[test]
fn cache_scope_key_is_none_for_default_and_isolated_for_custom_sources() {
    assert_eq!(PricingCatalogSource::default().cache_scope_key(), None);

    let a = PricingCatalogSource::resolve(None, None, Some("https://mirror-a.example/models.json"));
    let b = PricingCatalogSource::resolve(None, None, Some("https://mirror-b.example/models.json"));
    let key_a = a.cache_scope_key().expect("custom source A key");
    let key_b = b.cache_scope_key().expect("custom source B key");
    assert_eq!(key_a.len(), 16);
    assert_eq!(key_b.len(), 16);
    assert_ne!(key_a, key_b);
    assert_eq!(
        a.cache_scope_key().as_deref(),
        Some(key_a.as_str()),
        "scope key must be deterministic"
    );
}

#[test]
fn validate_accepts_https_loopback_http_and_existing_local_file() {
    assert_eq!(
        validate_pricing_catalog_source("  https://models.dev/api.json  ").unwrap(),
        "https://models.dev/api.json"
    );
    assert_eq!(
        validate_pricing_catalog_source("http://127.0.0.1:8787/pricing.json").unwrap(),
        "http://127.0.0.1:8787/pricing.json"
    );
    assert_eq!(
        validate_pricing_catalog_source("http://localhost:3000/v1/models").unwrap(),
        "http://localhost:3000/v1/models"
    );
    assert_eq!(
        validate_pricing_catalog_source("http://[::1]:8080/prices.json").unwrap(),
        "http://[::1]:8080/prices.json"
    );

    let dir =
        std::env::temp_dir().join(format!("assetiweave-pricing-src-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("prices.json");
    std::fs::write(&file_path, "{}").unwrap();
    let file_str = file_path.to_str().unwrap();

    assert_eq!(validate_pricing_catalog_source(file_str).unwrap(), file_str);
    assert!(validate_pricing_catalog_source(dir.to_str().unwrap()).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn validate_rejects_remote_http_userinfo_whitespace_and_relative_or_missing_paths() {
    assert!(validate_pricing_catalog_source("").is_err());
    assert!(validate_pricing_catalog_source("   ").is_err());
    assert!(validate_pricing_catalog_source("http://example.com/prices.json").is_err());
    assert!(validate_pricing_catalog_source("https://user:pass@example.com/prices.json").is_err());
    assert!(validate_pricing_catalog_source("https://localhost/prices.json").is_ok());
    assert!(validate_pricing_catalog_source("https://invalidhost/prices.json").is_err());
    assert!(validate_pricing_catalog_source("ftp://example.com/prices.json").is_err());
    assert!(validate_pricing_catalog_source("https://example.com/a b.json").is_err());
    assert!(validate_pricing_catalog_source("relative/prices.json").is_err());
    assert!(validate_pricing_catalog_source("/definitely/nonexistent/prices.json").is_err());

    let too_long = format!("https://example.com/{}", "a".repeat(MAX_PRICING_SOURCE_LEN));
    assert!(validate_pricing_catalog_source(&too_long).is_err());
}

#[test]
fn loopback_http_detection_matches_only_plain_http_loopback() {
    assert!(PricingCatalogSource::is_loopback_http(
        "http://127.0.0.1:8080/models"
    ));
    assert!(PricingCatalogSource::is_loopback_http(
        "http://localhost:1420/models"
    ));
    assert!(PricingCatalogSource::is_loopback_http(
        "http://[::1]:9000/models"
    ));
    assert!(!PricingCatalogSource::is_loopback_http(
        "https://127.0.0.1:8080/models"
    ));
    assert!(!PricingCatalogSource::is_loopback_http(
        "http://example.com/models"
    ));
    assert!(!PricingCatalogSource::is_loopback_http("/tmp/local.json"));
}
