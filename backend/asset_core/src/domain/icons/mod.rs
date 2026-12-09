use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Origin layer of an effective brand icon.
///
/// Resolution order is fixed: `User` (tenant override) > `Remote` > `Builtin` >
/// `AcpMarket` > safe 1-2 character monogram fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BrandIconSource {
    Builtin,
    Remote,
    AcpMarket,
    User,
}

impl BrandIconSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::Remote => "remote",
            Self::AcpMarket => "acp_market",
            Self::User => "user",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "builtin" => Some(Self::Builtin),
            "remote" => Some(Self::Remote),
            "acp_market" => Some(Self::AcpMarket),
            "user" => Some(Self::User),
            _ => None,
        }
    }

    /// Write priority inside `brand_icon_catalog`; a lower rank never
    /// overwrites a higher-ranked row.
    pub fn catalog_rank(self) -> u8 {
        match self {
            Self::Remote => 3,
            Self::Builtin => 2,
            Self::AcpMarket => 1,
            Self::User => 4,
        }
    }
}

/// Global catalog row (`brand_icon_catalog`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrandIconCatalogEntry {
    pub brand_key: String,
    pub display_name: String,
    pub aliases: Vec<String>,
    pub accent_color: Option<String>,
    pub legacy_icon: String,
    pub svg_content: String,
    pub source: BrandIconSource,
    pub source_url: Option<String>,
    pub content_hash: String,
    pub updated_at: String,
}

/// Tenant scoped user override row (`brand_icon_overrides`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrandIconOverride {
    pub tenant_id: String,
    pub brand_key: String,
    pub display_icon: Option<String>,
    pub svg_content: Option<String>,
    pub accent_color: Option<String>,
    pub updated_at: String,
}

/// Effective icon for one brand key, merged across catalog and overrides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrandIconEntry {
    pub brand_key: String,
    pub display_name: String,
    pub aliases: Vec<String>,
    pub accent_color: Option<String>,
    pub legacy_icon: String,
    pub svg_content: String,
    pub source: BrandIconSource,
    pub source_url: Option<String>,
    pub content_hash: String,
    pub updated_at: String,
    pub customized: bool,
}

/// Merged registry view handed to the frontend for one tenant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrandIconRegistryView {
    pub tenant_id: String,
    pub icons: Vec<BrandIconEntry>,
}

/// Canonical brand key form shared with `frontend/src/config/appIdentity.ts`
/// and `scripts/app-icons.mjs`: `trim().to_lowercase().replace('_', "-")`.
pub fn normalize_brand_key(value: &str) -> String {
    value.trim().to_lowercase().replace('_', "-")
}

/// Safe 1-2 character monogram used when no explicit `legacy_icon` exists.
pub fn monogram_for(display_name: &str) -> String {
    let upper = display_name.trim().to_uppercase();
    let mut chars = upper.chars().filter(|ch| !ch.is_whitespace());
    let first = chars.next();
    let second = chars.next();
    match (first, second) {
        (Some(first), Some(second)) if second.is_alphanumeric() => {
            format!("{first}{second}")
        }
        (Some(first), _) => first.to_string(),
        _ => "?".to_string(),
    }
}

/// Merge one catalog row with an optional tenant override.
pub fn merge_brand_icon(
    brand_key: &str,
    catalog: Option<&BrandIconCatalogEntry>,
    override_row: Option<&BrandIconOverride>,
) -> BrandIconEntry {
    let key = normalize_brand_key(brand_key);
    let display_name = catalog
        .map(|row| row.display_name.clone())
        .unwrap_or_else(|| key.clone());
    let aliases = catalog.map(|row| row.aliases.clone()).unwrap_or_default();
    let override_svg = override_row
        .and_then(|row| row.svg_content.as_deref())
        .filter(|value| !value.trim().is_empty());
    let svg_content = override_svg
        .map(str::to_string)
        .or_else(|| catalog.map(|row| row.svg_content.clone()))
        .unwrap_or_default();
    let accent_color = override_row
        .and_then(|row| row.accent_color.clone())
        .or_else(|| catalog.and_then(|row| row.accent_color.clone()));
    let legacy_icon = override_row
        .and_then(|row| row.display_icon.clone())
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            catalog
                .map(|row| row.legacy_icon.clone())
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| monogram_for(&display_name));
    let customized = override_row.is_some();
    let source = if customized {
        BrandIconSource::User
    } else {
        catalog
            .map(|row| row.source)
            .unwrap_or(BrandIconSource::User)
    };
    let source_url = catalog.and_then(|row| row.source_url.clone());
    let content_hash = catalog
        .map(|row| row.content_hash.clone())
        .unwrap_or_default();
    let updated_at = override_row
        .map(|row| row.updated_at.clone())
        .or_else(|| catalog.map(|row| row.updated_at.clone()))
        .unwrap_or_default();
    BrandIconEntry {
        brand_key: key,
        display_name,
        aliases,
        accent_color,
        legacy_icon,
        svg_content,
        source,
        source_url,
        content_hash,
        updated_at,
        customized,
    }
}

#[cfg(test)]
#[path = "icons_tests.rs"]
mod tests;
