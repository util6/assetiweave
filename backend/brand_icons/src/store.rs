//! Icon center storage: global catalog cache plus tenant scoped overrides.
//!
//! Every write runs inside one transaction and advances the existing `settings`
//! state domain in the same transaction — but only when the row really changed,
//! so idempotent re-seeding and ETag 304 re-runs never inflate the revision.

use asset_core::domain::StateDomain;
use crate::domain::{
    merge_brand_icon, normalize_brand_key, BrandIconCatalogEntry, BrandIconOverride,
    BrandIconRegistryView, BrandIconSource,
};
use asset_core::store::{bump_state_revision_sqlx, StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row, SqlitePool};

const SELECT_CATALOG: &str = r#"
SELECT brand_key, display_name, aliases_json, accent_color, legacy_icon, svg_content,
       source, source_url, content_hash, updated_at
FROM brand_icon_catalog
ORDER BY brand_key
"#;

const SELECT_CATALOG_ONE: &str = r#"
SELECT brand_key, display_name, aliases_json, accent_color, legacy_icon, svg_content,
       source, source_url, content_hash, updated_at
FROM brand_icon_catalog
WHERE brand_key = ?1
"#;

const UPSERT_CATALOG: &str = r#"
INSERT INTO brand_icon_catalog (
    brand_key, display_name, aliases_json, accent_color, legacy_icon, svg_content,
    source, source_url, content_hash, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
ON CONFLICT(brand_key) DO UPDATE SET
    display_name = excluded.display_name,
    aliases_json = excluded.aliases_json,
    accent_color = excluded.accent_color,
    legacy_icon = excluded.legacy_icon,
    svg_content = excluded.svg_content,
    source = excluded.source,
    source_url = excluded.source_url,
    content_hash = excluded.content_hash,
    updated_at = excluded.updated_at
"#;

const SELECT_OVERRIDES: &str = r#"
SELECT brand_key, display_icon, svg_content, accent_color, updated_at
FROM brand_icon_overrides
ORDER BY brand_key
"#;

const SELECT_OVERRIDE_ONE: &str = r#"
SELECT brand_key, display_icon, svg_content, accent_color, updated_at
FROM brand_icon_overrides
WHERE brand_key = ?1
"#;

const UPSERT_OVERRIDE: &str = r#"
INSERT INTO brand_icon_overrides (
    brand_key, display_icon, svg_content, accent_color, updated_at
) VALUES (?1, ?2, ?3, ?4, ?5)
ON CONFLICT(brand_key) DO UPDATE SET
    display_icon = excluded.display_icon,
    svg_content = excluded.svg_content,
    accent_color = excluded.accent_color,
    updated_at = excluded.updated_at
"#;

const DELETE_OVERRIDE: &str = "DELETE FROM brand_icon_overrides WHERE brand_key = ?1";

pub async fn load_brand_icon_catalog_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<BrandIconCatalogEntry>> {
    let rows = sqlx::query(SELECT_CATALOG)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_catalog_row).collect()
}

pub async fn load_brand_icon_overrides_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<BrandIconOverride>> {
    let rows = sqlx::query(SELECT_OVERRIDES)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    rows.iter().map(map_override_row).collect()
}

pub async fn load_brand_icon_override_sqlx(
    pool: &SqlitePool,
    brand_key: &str,
) -> StoreResult<Option<BrandIconOverride>> {
    let normalized = normalize_brand_key(brand_key);
    let row = sqlx::query(SELECT_OVERRIDE_ONE)
        .bind(normalized)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?;
    row.as_ref().map(map_override_row).transpose()
}

/// Merged registry view: every catalog key plus every override-only key,
/// resolved through the fixed `user > remote > builtin > acp_market` priority.
pub async fn load_brand_icon_registry_sqlx(
    pool: &SqlitePool,
) -> StoreResult<BrandIconRegistryView> {
    let catalog = load_brand_icon_catalog_sqlx(pool).await?;
    let overrides = load_brand_icon_overrides_sqlx(pool).await?;

    let mut keys: Vec<String> = Vec::with_capacity(catalog.len() + overrides.len());
    for row in &catalog {
        keys.push(normalize_brand_key(&row.brand_key));
    }
    for row in &overrides {
        keys.push(normalize_brand_key(&row.brand_key));
    }
    keys.sort();
    keys.dedup();

    let icons = keys
        .into_iter()
        .map(|key| {
            let catalog_row = catalog
                .iter()
                .find(|row| normalize_brand_key(&row.brand_key) == key);
            let override_row = overrides
                .iter()
                .find(|row| normalize_brand_key(&row.brand_key) == key);
            merge_brand_icon(&key, catalog_row, override_row)
        })
        .collect();

    Ok(BrandIconRegistryView { icons })
}

/// Insert or update one catalog row.
///
/// Returns `true` when the row was really written. A lower ranked source never
/// overwrites a higher ranked row, and an identical payload is a zero-write
/// no-op; both skip the `settings` revision bump.
#[cfg(test)]
pub async fn upsert_brand_icon_catalog_sqlx(
    pool: &SqlitePool,
    entry: &BrandIconCatalogEntry,
) -> StoreResult<bool> {
    Ok(upsert_brand_icon_catalog_batch_sqlx(pool, std::slice::from_ref(entry), true).await? > 0)
}

/// Insert or update one tenant override row. Returns `true` on a real change.
pub async fn upsert_brand_icon_override_sqlx(
    pool: &SqlitePool,
    row: &BrandIconOverride,
) -> StoreResult<bool> {
    let brand_key = normalize_brand_key(&row.brand_key);
    let mut tx = asset_core::store::begin_immediate(pool).await?;
    let existing = sqlx::query(SELECT_OVERRIDE_ONE)
        .bind(&brand_key)
        .fetch_optional(&mut *tx)
        .await
        .map_err(StoreError::external)?
        .as_ref()
        .map(map_override_row)
        .transpose()?;

    if let Some(existing) = &existing {
        if override_payload_equal(existing, row) {
            return Ok(false);
        }
    }

    sqlx::query(UPSERT_OVERRIDE)
        .bind(&brand_key)
        .bind(blank_to_none(&row.display_icon))
        .bind(blank_to_none(&row.svg_content))
        .bind(blank_to_none(&row.accent_color))
        .bind(Utc::now().to_rfc3339())
        .execute(&mut *tx)
        .await
        .map_err(StoreError::external)?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Settings).await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(true)
}

/// Delete one override row. Returns `false` (and no bump) when the row
/// does not exist.
pub async fn delete_brand_icon_override_sqlx(
    pool: &SqlitePool,
    brand_key: &str,
) -> StoreResult<bool> {
    let brand_key = normalize_brand_key(brand_key);
    let mut tx = asset_core::store::begin_immediate(pool).await?;
    let result = sqlx::query(DELETE_OVERRIDE)
        .bind(&brand_key)
        .execute(&mut *tx)
        .await
        .map_err(StoreError::external)?;
    if result.rows_affected() == 0 {
        return Ok(false);
    }
    bump_state_revision_sqlx(&mut tx, StateDomain::Settings).await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(true)
}

/// Upsert a batch of catalog entries inside a single SQLite transaction.
///
/// Respects source rank (`user > remote > builtin > acp_market`), skips
/// identical payloads, and advances `StateDomain::Settings` at most once
/// across all tenants when `bump_revisions` is true and at least one row
/// actually changed.
pub async fn upsert_brand_icon_catalog_batch_sqlx(
    pool: &SqlitePool,
    entries: &[BrandIconCatalogEntry],
    bump_revisions: bool,
) -> StoreResult<usize> {
    if entries.is_empty() {
        return Ok(0);
    }
    let mut tx = asset_core::store::begin_immediate(pool).await?;
    let mut written = 0usize;
    let now = Utc::now().to_rfc3339();
    for entry in entries {
        let brand_key = normalize_brand_key(&entry.brand_key);
        let existing = sqlx::query(SELECT_CATALOG_ONE)
            .bind(&brand_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(StoreError::external)?
            .as_ref()
            .map(map_catalog_row)
            .transpose()?;
        if let Some(existing) = &existing {
            if entry.source.catalog_rank() < existing.source.catalog_rank() {
                continue;
            }
            if catalog_payload_equal(existing, entry) {
                continue;
            }
        }
        let aliases_json = serde_json::to_string(&entry.aliases).map_err(StoreError::external)?;
        sqlx::query(UPSERT_CATALOG)
            .bind(&brand_key)
            .bind(&entry.display_name)
            .bind(&aliases_json)
            .bind(&entry.accent_color)
            .bind(&entry.legacy_icon)
            .bind(&entry.svg_content)
            .bind(entry.source.as_str())
            .bind(&entry.source_url)
            .bind(&entry.content_hash)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(StoreError::external)?;
        written += 1;
    }
    if written > 0 && bump_revisions {
        bump_state_revision_sqlx(&mut tx, StateDomain::Settings).await?;
    }
    tx.commit().await.map_err(StoreError::external)?;
    Ok(written)
}

pub async fn has_brand_icon_migration_sqlx(pool: &SqlitePool) -> StoreResult<bool> {
    let exists = sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM brand_icon_migrations WHERE id = 'default' LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?;
    Ok(exists.is_some())
}

/// Apply the one-time shortcut custom-appearance migration.
///
/// Inserts missing overrides (`ON CONFLICT DO NOTHING` so existing user
/// overrides win) and records completion in `brand_icon_migrations`.
pub async fn apply_brand_icon_legacy_migration_sqlx(
    pool: &SqlitePool,
    overrides: &[BrandIconOverride],
) -> StoreResult<usize> {
    let mut tx = asset_core::store::begin_immediate(pool).await?;
    let already_done = sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM brand_icon_migrations WHERE id = 'default' LIMIT 1",
    )
    .fetch_optional(&mut *tx)
    .await
    .map_err(StoreError::external)?
    .is_some();
    if already_done {
        return Ok(0);
    }

    let now = Utc::now().to_rfc3339();
    let mut inserted = 0usize;
    for row in overrides {
        let brand_key = normalize_brand_key(&row.brand_key);
        let result = sqlx::query(
            "INSERT INTO brand_icon_overrides (
                brand_key, display_icon, svg_content, accent_color, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(brand_key) DO NOTHING",
        )
        .bind(&brand_key)
        .bind(blank_to_none(&row.display_icon))
        .bind(blank_to_none(&row.svg_content))
        .bind(blank_to_none(&row.accent_color))
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(StoreError::external)?;
        if result.rows_affected() > 0 {
            inserted += 1;
        }
    }

    sqlx::query(
        "INSERT INTO brand_icon_migrations (id, migrated_at)
         VALUES ('default', ?1)
         ON CONFLICT(id) DO NOTHING",
    )
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;

    tx.commit().await.map_err(StoreError::external)?;
    Ok(inserted)
}

fn catalog_payload_equal(left: &BrandIconCatalogEntry, right: &BrandIconCatalogEntry) -> bool {
    left.display_name == right.display_name
        && left.aliases == right.aliases
        && left.accent_color == right.accent_color
        && left.legacy_icon == right.legacy_icon
        && left.svg_content == right.svg_content
        && left.source == right.source
        && left.source_url == right.source_url
        && left.content_hash == right.content_hash
}

fn override_payload_equal(left: &BrandIconOverride, right: &BrandIconOverride) -> bool {
    blank_to_none(&left.display_icon) == blank_to_none(&right.display_icon)
        && blank_to_none(&left.svg_content) == blank_to_none(&right.svg_content)
        && blank_to_none(&left.accent_color) == blank_to_none(&right.accent_color)
}

fn blank_to_none(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn map_catalog_row(row: &sqlx::sqlite::SqliteRow) -> StoreResult<BrandIconCatalogEntry> {
    let aliases_json: String = row.try_get("aliases_json").map_err(StoreError::external)?;
    let aliases: Vec<String> = serde_json::from_str(&aliases_json).unwrap_or_default();
    let source: String = row.try_get("source").map_err(StoreError::external)?;
    Ok(BrandIconCatalogEntry {
        brand_key: row.try_get("brand_key").map_err(StoreError::external)?,
        display_name: row.try_get("display_name").map_err(StoreError::external)?,
        aliases,
        accent_color: row.try_get("accent_color").map_err(StoreError::external)?,
        legacy_icon: row.try_get("legacy_icon").map_err(StoreError::external)?,
        svg_content: row.try_get("svg_content").map_err(StoreError::external)?,
        source: BrandIconSource::parse(&source).unwrap_or(BrandIconSource::AcpMarket),
        source_url: row.try_get("source_url").map_err(StoreError::external)?,
        content_hash: row.try_get("content_hash").map_err(StoreError::external)?,
        updated_at: row.try_get("updated_at").map_err(StoreError::external)?,
    })
}

fn map_override_row(row: &sqlx::sqlite::SqliteRow) -> StoreResult<BrandIconOverride> {
    Ok(BrandIconOverride {
        brand_key: row.try_get("brand_key").map_err(StoreError::external)?,
        display_icon: row.try_get("display_icon").map_err(StoreError::external)?,
        svg_content: row.try_get("svg_content").map_err(StoreError::external)?,
        accent_color: row.try_get("accent_color").map_err(StoreError::external)?,
        updated_at: row.try_get("updated_at").map_err(StoreError::external)?,
    })
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
