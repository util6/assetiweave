//! Application service methods & startup seeding for the SQLite brand icon
//! center (#391).

use crate::{
    domain::{
        normalize_brand_key, BrandIconCatalogEntry, BrandIconOverride, BrandIconRegistryView,
        BrandIconSource,
    },
    store::{
        apply_brand_icon_legacy_migration_sqlx, delete_brand_icon_override_sqlx,
        has_brand_icon_migration_sqlx, load_brand_icon_override_sqlx,
        load_brand_icon_registry_sqlx, upsert_brand_icon_catalog_batch_sqlx,
        upsert_brand_icon_override_sqlx,
    },
    svg_sanitizer::{sanitize_svg, svg_content_hash},
};
use asset_core::contracts::AppError;
use asset_core::contracts::AppResult;
use asset_core::contracts::AppShortcutIconSvg;
use asset_core::runtime::app_registry::accent_color_for;
use asset_core::runtime::app_registry::builtin_brand_icon_seeds;
use asset_core::runtime::app_registry::legacy_icon_for;
use asset_core::runtime::KernelRuntime;
use chrono::Utc;
use schemars::JsonSchema;
use serde::Deserialize;
use sqlx::SqlitePool;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SetBrandIconOverrideParams {
    #[serde(alias = "brandKey")]
    pub brand_key: String,
    #[serde(default, alias = "svgContent")]
    pub svg_content: Option<String>,
    #[serde(default, alias = "displayIcon")]
    pub display_icon: Option<String>,
    #[serde(default, alias = "accentColor")]
    pub accent_color: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ResetBrandIconOverrideParams {
    #[serde(alias = "brandKey")]
    pub brand_key: String,
}

#[derive(Clone)]
pub struct BrandIconsService {
    pub(crate) kernel: std::sync::Arc<KernelRuntime>,
}

impl BrandIconsService {
    pub fn new(kernel: std::sync::Arc<KernelRuntime>) -> Self {
        Self { kernel }
    }

    /// Return the merged brand icon registry (`user > remote > builtin > acp_market`).
    pub async fn list_brand_icons(&self) -> AppResult<BrandIconRegistryView> {
        Ok(load_brand_icon_registry_sqlx(self.kernel.pool()).await?)
    }

    /// Create or update one brand icon override.
    ///
    /// Omitted (`None`) fields preserve any existing override value; empty
    /// strings explicitly clear that field. Clearing all fields removes the
    /// override row cleanly. Actual changes advance `StateDomain::Settings` in
    /// the same SQLite transaction.
    pub async fn set_brand_icon_override(
        &self,
        params: SetBrandIconOverrideParams,
    ) -> AppResult<BrandIconRegistryView> {
        let brand_key = normalize_brand_key(&params.brand_key);
        if brand_key.is_empty() {
            return Err(AppError::Validation(
                "brandKey must not be empty".to_string(),
            ));
        }
        let pool = self.kernel.pool();
        let existing = load_brand_icon_override_sqlx(pool, &brand_key).await?;

        let svg_content = match params.svg_content {
            None => existing.as_ref().and_then(|row| row.svg_content.clone()),
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => {
                let sanitized =
                    sanitize_svg(&raw).map_err(|error| AppError::Validation(error.to_string()))?;
                Some(sanitized)
            }
        };

        let display_icon = match params.display_icon {
            None => existing.as_ref().and_then(|row| row.display_icon.clone()),
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => {
                let trimmed = raw.trim();
                if trimmed.chars().count() > 8 {
                    return Err(AppError::Validation(
                        "displayIcon must be at most 8 characters".to_string(),
                    ));
                }
                Some(trimmed.to_string())
            }
        };

        let accent_color = match params.accent_color {
            None => existing.as_ref().and_then(|row| row.accent_color.clone()),
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => {
                let trimmed = raw.trim();
                if !is_valid_hex_color(trimmed) {
                    return Err(AppError::Validation(format!(
                        "accentColor must be a 6-digit hex color (#RRGGBB), got `{trimmed}`"
                    )));
                }
                Some(trimmed.to_string())
            }
        };

        if svg_content.is_none() && display_icon.is_none() && accent_color.is_none() {
            delete_brand_icon_override_sqlx(pool, &brand_key).await?;
        } else {
            let row = BrandIconOverride {
                brand_key,
                display_icon,
                svg_content,
                accent_color,
                updated_at: Utc::now().to_rfc3339(),
            };
            upsert_brand_icon_override_sqlx(pool, &row).await?;
        }

        Ok(load_brand_icon_registry_sqlx(pool).await?)
    }

    /// Remove the override for `brand_key` so resolution falls back to
    /// `remote > builtin > acp_market`.
    pub async fn reset_brand_icon_override(
        &self,
        brand_key: &str,
    ) -> AppResult<BrandIconRegistryView> {
        let normalized = normalize_brand_key(brand_key);
        if normalized.is_empty() {
            return Err(AppError::Validation(
                "brandKey must not be empty".to_string(),
            ));
        }
        let pool = self.kernel.pool();
        delete_brand_icon_override_sqlx(pool, &normalized).await?;
        Ok(load_brand_icon_registry_sqlx(pool).await?)
    }
}

/// Seed compile-time builtin brands into `brand_icon_catalog` (`source = 'builtin'`).
///
/// Idempotent and rank-safe: never overwrites `remote` catalog rows or `user`
/// overrides, and never bumps `state_revisions` during startup bootstrap.
pub async fn seed_builtin_brand_icons_on_startup(pool: &SqlitePool) -> AppResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut entries = Vec::new();
    for seed in builtin_brand_icon_seeds() {
        let svg_content = sanitize_svg(&seed.svg).map_err(|error| {
            AppError::External(format!(
                "invalid builtin brand SVG for `{}`: {error}",
                seed.id
            ))
        })?;
        let content_hash = svg_content_hash(&svg_content);
        let aliases = seed
            .aliases
            .into_iter()
            .map(|alias| normalize_brand_key(&alias))
            .filter(|alias| !alias.is_empty())
            .collect();
        entries.push(BrandIconCatalogEntry {
            brand_key: normalize_brand_key(&seed.id),
            display_name: seed.display_name,
            aliases,
            accent_color: Some(seed.accent_color),
            legacy_icon: seed.legacy_icon,
            svg_content,
            source: BrandIconSource::Builtin,
            source_url: None,
            content_hash,
            updated_at: now.clone(),
        });
    }
    upsert_brand_icon_catalog_batch_sqlx(pool, &entries, false).await?;
    Ok(())
}

/// Legacy shortcut appearance row projected by startup orchestration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyShortcutIconRow {
    pub profile_id: String,
    pub display_icon: String,
    pub accent_color: String,
    pub icon_svg: Option<AppShortcutIconSvg>,
}

/// One-time migration of legacy custom SVG / non-default accent color from
/// `app_shortcut_items` into `brand_icon_overrides`.
pub async fn migrate_legacy_shortcut_icons_once(
    pool: &SqlitePool,
    shortcuts: &[LegacyShortcutIconRow],
) -> AppResult<()> {
    if has_brand_icon_migration_sqlx(pool).await? {
        return Ok(());
    }
    let now = Utc::now().to_rfc3339();
    let mut overrides = Vec::new();
    for shortcut in shortcuts {
        let brand_key = normalize_brand_key(&shortcut.profile_id);
        if brand_key.is_empty() {
            continue;
        }
        let svg_content = shortcut
            .icon_svg
            .as_ref()
            .and_then(|legacy_svg| sanitize_legacy_shortcut_svg(&brand_key, legacy_svg));
        let custom_accent = detect_custom_accent(&brand_key, &shortcut.accent_color);
        let custom_display_icon = detect_custom_display_icon(&brand_key, &shortcut.display_icon);

        if svg_content.is_some() || custom_accent.is_some() || custom_display_icon.is_some() {
            overrides.push(BrandIconOverride {
                brand_key,
                display_icon: custom_display_icon,
                svg_content,
                accent_color: custom_accent,
                updated_at: now.clone(),
            });
        }
    }
    apply_brand_icon_legacy_migration_sqlx(pool, &overrides).await?;
    Ok(())
}

fn detect_custom_accent(brand_key: &str, accent_color: &str) -> Option<String> {
    let trimmed = accent_color.trim();
    if trimmed.is_empty() || !is_valid_hex_color(trimmed) {
        return None;
    }
    if brand_key == "custom" {
        return None;
    }
    match accent_color_for(brand_key) {
        Some(default_color) => {
            if trimmed.eq_ignore_ascii_case(default_color) {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        None => {
            if trimmed.eq_ignore_ascii_case("#8c909f") {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
    }
}

fn detect_custom_display_icon(brand_key: &str, display_icon: &str) -> Option<String> {
    let trimmed = display_icon.trim();
    if trimmed.is_empty() || trimmed.starts_with("app:") {
        return None;
    }
    match legacy_icon_for(brand_key) {
        Some(default_icon) if trimmed == default_icon => None,
        _ => Some(trimmed.to_string()),
    }
}

fn sanitize_legacy_shortcut_svg(
    brand_key: &str,
    legacy_svg: &AppShortcutIconSvg,
) -> Option<String> {
    if legacy_svg.paths.is_empty() {
        return None;
    }
    let view_box = legacy_svg
        .view_box
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("0 0 24 24");
    let mut raw = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{}\" fill=\"currentColor\">",
        escape_xml_attr(view_box)
    );
    for path in &legacy_svg.paths {
        raw.push_str("<path d=\"");
        raw.push_str(&escape_xml_attr(&path.d));
        raw.push('"');
        if let Some(fill_rule) = path.fill_rule.as_deref().filter(|v| !v.trim().is_empty()) {
            raw.push_str(" fill-rule=\"");
            raw.push_str(&escape_xml_attr(fill_rule));
            raw.push('"');
        }
        if let Some(clip_rule) = path.clip_rule.as_deref().filter(|v| !v.trim().is_empty()) {
            raw.push_str(" clip-rule=\"");
            raw.push_str(&escape_xml_attr(clip_rule));
            raw.push('"');
        }
        raw.push_str("/>");
    }
    raw.push_str("</svg>");
    match sanitize_svg(&raw) {
        Ok(sanitized) => {
            let legacy_hash = svg_content_hash(&sanitized);
            let same_as_builtin = builtin_brand_icon_seeds()
                .into_iter()
                .find(|seed| normalize_brand_key(&seed.id) == brand_key)
                .and_then(|seed| sanitize_svg(&seed.svg).ok())
                .is_some_and(|builtin_svg| svg_content_hash(&builtin_svg) == legacy_hash);
            if same_as_builtin {
                None
            } else {
                Some(sanitized)
            }
        }
        Err(error) => {
            tracing::warn!(
                action = "brand_icon.legacy_migration.skip_svg",
                brand_key = %brand_key,
                %error,
                "skipped unsafe or malformed legacy shortcut icon SVG"
            );
            None
        }
    }
}

fn escape_xml_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(crate) fn is_valid_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
