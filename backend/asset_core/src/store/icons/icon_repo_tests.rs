use super::*;
use crate::backend::domain::{BrandIconSource, StateDomain};
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "default";

fn catalog_entry(key: &str, source: BrandIconSource, svg: &str) -> BrandIconCatalogEntry {
    BrandIconCatalogEntry {
        brand_key: key.to_string(),
        display_name: format!("Brand {key}"),
        aliases: vec![format!("{key}-alias")],
        accent_color: Some("#112233".to_string()),
        legacy_icon: "B".to_string(),
        svg_content: svg.to_string(),
        source,
        source_url: None,
        content_hash: crate::backend::infrastructure::svg_sanitizer::svg_content_hash(svg),
        updated_at: "2026-12-09T00:00:00Z".to_string(),
    }
}

fn override_row(key: &str, svg: Option<&str>, accent: Option<&str>) -> BrandIconOverride {
    BrandIconOverride {
        tenant_id: TENANT.to_string(),
        brand_key: key.to_string(),
        display_icon: None,
        svg_content: svg.map(str::to_string),
        accent_color: accent.map(str::to_string),
        updated_at: "2026-12-09T00:00:00Z".to_string(),
    }
}

async fn settings_revision(pool: &sqlx::SqlitePool, tenant_id: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT COALESCE(MAX(revision), 0) FROM state_revisions WHERE tenant_id = ?1 AND domain = ?2",
    )
    .bind(tenant_id)
    .bind(StateDomain::Settings.as_str())
    .fetch_one(pool)
    .await
    .expect("read settings revision")
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_upsert_inserts_and_advances_the_settings_domain() {
    let pool = create_test_pool().await;
    let before = settings_revision(&pool, TENANT).await;

    let written = upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("goose", BrandIconSource::AcpMarket, "<svg/>"),
    )
    .await
    .expect("insert catalog row");

    assert!(written);
    assert_eq!(settings_revision(&pool, TENANT).await, before + 1);
    let catalog = load_brand_icon_catalog_sqlx(&pool)
        .await
        .expect("load catalog");
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].brand_key, "goose");
    assert_eq!(catalog[0].source, BrandIconSource::AcpMarket);
    assert_eq!(catalog[0].aliases, vec!["goose-alias".to_string()]);
}

#[tokio::test(flavor = "multi_thread")]
async fn catalog_writes_respect_the_four_level_source_priority() {
    let pool = create_test_pool().await;

    upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("claude", BrandIconSource::Remote, "<svg id=\"remote\"/>"),
    )
    .await
    .expect("seed remote");

    let builtin = upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("claude", BrandIconSource::Builtin, "<svg id=\"builtin\"/>"),
    )
    .await
    .expect("builtin must not overwrite remote");
    assert!(!builtin, "builtin never overwrites a remote row");

    let market = upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("claude", BrandIconSource::AcpMarket, "<svg id=\"market\"/>"),
    )
    .await
    .expect("acp market must not overwrite remote");
    assert!(!market, "acp market never overwrites a remote row");

    let catalog = load_brand_icon_catalog_sqlx(&pool).await.expect("load");
    assert_eq!(catalog[0].svg_content, "<svg id=\"remote\"/>");

    let remote_again = upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("claude", BrandIconSource::Remote, "<svg id=\"remote2\"/>"),
    )
    .await
    .expect("remote may update its own row");
    assert!(remote_again);
    assert_eq!(
        load_brand_icon_catalog_sqlx(&pool).await.expect("load")[0].svg_content,
        "<svg id=\"remote2\"/>"
    );

    upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("codex", BrandIconSource::AcpMarket, "<svg id=\"market\"/>"),
    )
    .await
    .expect("seed acp market");
    let builtin_over_market = upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("codex", BrandIconSource::Builtin, "<svg id=\"builtin\"/>"),
    )
    .await
    .expect("builtin may overwrite acp market");
    assert!(builtin_over_market);
    let market_over_builtin = upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("codex", BrandIconSource::AcpMarket, "<svg id=\"market2\"/>"),
    )
    .await
    .expect("acp market must not overwrite builtin");
    assert!(!market_over_builtin);
}

#[tokio::test(flavor = "multi_thread")]
async fn rewriting_identical_catalog_content_never_bumps_the_revision() {
    let pool = create_test_pool().await;
    let entry = catalog_entry("gemini", BrandIconSource::Builtin, "<svg/>");
    upsert_brand_icon_catalog_sqlx(&pool, &entry)
        .await
        .expect("first write");
    let before = settings_revision(&pool, TENANT).await;

    let written = upsert_brand_icon_catalog_sqlx(&pool, &entry)
        .await
        .expect("idempotent rewrite");

    assert!(!written, "identical content must not write");
    assert_eq!(settings_revision(&pool, TENANT).await, before);
}

#[tokio::test(flavor = "multi_thread")]
async fn overrides_are_tenant_scoped_and_win_over_the_catalog() {
    let pool = create_test_pool().await;
    upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("claude", BrandIconSource::Builtin, "<svg id=\"builtin\"/>"),
    )
    .await
    .expect("seed catalog");

    upsert_brand_icon_override_sqlx(
        &pool,
        &override_row("claude", Some("<svg id=\"mine\"/>"), Some("#abcdef")),
    )
    .await
    .expect("write override");

    let default_view = load_brand_icon_registry_sqlx(&pool, TENANT)
        .await
        .expect("view");
    let claude = default_view
        .icons
        .iter()
        .find(|icon| icon.brand_key == "claude")
        .expect("claude entry");
    assert_eq!(claude.svg_content, "<svg id=\"mine\"/>");
    assert_eq!(claude.accent_color.as_deref(), Some("#abcdef"));
    assert_eq!(claude.source, BrandIconSource::User);
    assert!(claude.customized);

    let other_view = load_brand_icon_registry_sqlx(&pool, "tenant-b")
        .await
        .expect("other tenant view");
    let other_claude = other_view
        .icons
        .iter()
        .find(|icon| icon.brand_key == "claude")
        .expect("claude entry for tenant b");
    assert_eq!(other_claude.svg_content, "<svg id=\"builtin\"/>");
    assert!(!other_claude.customized);
    assert_eq!(other_claude.source, BrandIconSource::Builtin);
}

#[tokio::test(flavor = "multi_thread")]
async fn override_only_keys_appear_and_reset_falls_back_to_the_next_layer() {
    let pool = create_test_pool().await;
    upsert_brand_icon_catalog_sqlx(
        &pool,
        &catalog_entry("claude", BrandIconSource::Builtin, "<svg id=\"builtin\"/>"),
    )
    .await
    .expect("seed catalog");
    upsert_brand_icon_override_sqlx(
        &pool,
        &override_row("my-agent", Some("<svg id=\"custom\"/>"), None),
    )
    .await
    .expect("write override-only key");
    upsert_brand_icon_override_sqlx(
        &pool,
        &override_row("claude", Some("<svg id=\"mine\"/>"), None),
    )
    .await
    .expect("write override");

    let view = load_brand_icon_registry_sqlx(&pool, TENANT)
        .await
        .expect("view");
    let keys = view
        .icons
        .iter()
        .map(|icon| icon.brand_key.clone())
        .collect::<Vec<_>>();
    assert_eq!(keys, vec!["claude".to_string(), "my-agent".to_string()]);
    let custom = view
        .icons
        .iter()
        .find(|icon| icon.brand_key == "my-agent")
        .expect("override-only entry");
    assert_eq!(custom.display_name, "my-agent");
    assert_eq!(custom.source, BrandIconSource::User);
    assert!(custom.customized);

    let before = settings_revision(&pool, TENANT).await;
    let deleted = delete_brand_icon_override_sqlx(&pool, TENANT, "claude")
        .await
        .expect("delete override");
    assert!(deleted);
    assert_eq!(settings_revision(&pool, TENANT).await, before + 1);

    let view = load_brand_icon_registry_sqlx(&pool, TENANT)
        .await
        .expect("view");
    let claude = view
        .icons
        .iter()
        .find(|icon| icon.brand_key == "claude")
        .expect("claude entry");
    assert_eq!(claude.svg_content, "<svg id=\"builtin\"/>");
    assert_eq!(claude.source, BrandIconSource::Builtin);
    assert!(!claude.customized);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_op_override_writes_and_deletes_never_bump_the_revision() {
    let pool = create_test_pool().await;
    let row = override_row("claude", Some("<svg id=\"mine\"/>"), None);
    upsert_brand_icon_override_sqlx(&pool, &row)
        .await
        .expect("first write");
    let before = settings_revision(&pool, TENANT).await;

    let written = upsert_brand_icon_override_sqlx(&pool, &row)
        .await
        .expect("idempotent rewrite");
    assert!(!written);
    assert_eq!(settings_revision(&pool, TENANT).await, before);

    let deleted = delete_brand_icon_override_sqlx(&pool, TENANT, "never-existed")
        .await
        .expect("delete missing override");
    assert!(!deleted);
    assert_eq!(settings_revision(&pool, TENANT).await, before);
}
