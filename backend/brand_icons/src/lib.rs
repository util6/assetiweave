#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Brand icon vertical slice (ADR-0029 / T08).
//!
//! Default-private flat modules with curated re-exports only. All SQL owned by
//! `brand_icon_catalog`, `brand_icon_overrides` and `brand_icon_migrations`
//! lives in [`store`]; `quick-xml` is exclusively consumed by [`svg_sanitizer`].

mod acp_cache;
mod domain;
mod registry;
mod service;
mod store;
mod svg_sanitizer;

#[cfg(test)]
mod test_support;

pub use acp_cache::{AcpMarketIconCandidate, ACP_OFFICIAL_ICON_PREFIX};
pub use domain::{
    merge_brand_icon, monogram_for, normalize_brand_key, BrandIconCatalogEntry, BrandIconEntry,
    BrandIconOverride, BrandIconRegistryView, BrandIconSource,
};
pub use registry::{
    validate_icon_registry_url, IconRegistrySourceView, SetIconRegistrySourceParams,
    ICON_REGISTRY_MANIFEST_SCHEMA_VERSION, ICON_REGISTRY_SOURCE_ENV,
};
pub use service::{
    migrate_legacy_shortcut_icons_once, seed_builtin_brand_icons_on_startup, BrandIconsService,
    LegacyShortcutIconRow, ResetBrandIconOverrideParams, SetBrandIconOverrideParams,
};
pub use svg_sanitizer::{sanitize_svg, svg_content_hash, SvgSanitizeError, MAX_SVG_BYTES};
