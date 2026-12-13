//! Offline model manifest with version gates and dynamic/static model merging.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::RwLock,
};

use agent_contracts::{DriverKind, ModelDescriptor};
use chrono::{DateTime, Utc};
use semver::Version;
use serde::Deserialize;

use crate::error::ProviderServiceError;

const BUNDLED_MANIFEST_JSON: &str = include_str!("model-manifest.json");

#[derive(Clone, Debug, Deserialize)]
struct ManifestEnvelope {
    version: u32,
    #[serde(default, rename = "updatedAt")]
    updated_at: Option<String>,
    #[serde(default, rename = "minimumAppVersion")]
    minimum_app_version: Option<String>,
    #[serde(default)]
    providers: BTreeMap<String, ManifestProvider>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ManifestProvider {
    #[serde(default, rename = "defaultModel")]
    default_model: Option<String>,
    #[serde(default)]
    models: Vec<ModelDescriptor>,
}

#[derive(Debug)]
pub struct ModelManifestStore {
    manifest: RwLock<ManifestEnvelope>,
    updated_at: Option<DateTime<Utc>>,
}

impl Default for ModelManifestStore {
    fn default() -> Self {
        Self::bundled()
    }
}

impl ModelManifestStore {
    /// Loads the bundled manifest, then overlays a newer compatible disk cache.
    pub fn new(cache_path: Option<&Path>) -> Self {
        let bundled = parse_manifest(BUNDLED_MANIFEST_JSON, env!("CARGO_PKG_VERSION"))
            .unwrap_or_else(|_| empty_manifest());
        let Some(path) = cache_path.filter(|path| path.is_file()) else {
            return Self::from_envelope(bundled);
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::from_envelope(bundled);
        };
        let Ok(cached) = parse_manifest(&raw, env!("CARGO_PKG_VERSION")) else {
            return Self::from_envelope(bundled);
        };
        if updated_at_millis(&cached) < updated_at_millis(&bundled) {
            return Self::from_envelope(bundled);
        }
        Self::from_envelope(cached)
    }

    /// Loads the bundled manifest with no disk cache.
    pub fn bundled() -> Self {
        let manifest = parse_manifest(BUNDLED_MANIFEST_JSON, env!("CARGO_PKG_VERSION"))
            .unwrap_or_else(|_| empty_manifest());
        Self::from_envelope(manifest)
    }

    /// Parses an explicit manifest payload (tests and future remote refresh).
    pub fn from_json(raw: &str, app_version: &str) -> Result<Self, ProviderServiceError> {
        let manifest = parse_manifest(raw, app_version)?;
        Ok(Self::from_envelope(manifest))
    }

    fn from_envelope(manifest: ManifestEnvelope) -> Self {
        let updated_at = parse_updated_at(&manifest);
        Self {
            manifest: RwLock::new(manifest),
            updated_at,
        }
    }

    pub fn updated_at(&self) -> Option<DateTime<Utc>> {
        self.updated_at
    }

    pub fn models(&self, driver: &DriverKind) -> Vec<ModelDescriptor> {
        self.manifest
            .read()
            .ok()
            .and_then(|manifest| manifest.providers.get(driver.as_str()).cloned())
            .map(|provider| provider.models)
            .unwrap_or_default()
    }

    pub fn default_model(&self, driver: &DriverKind) -> Option<String> {
        self.manifest
            .read()
            .ok()
            .and_then(|manifest| manifest.providers.get(driver.as_str()).cloned())
            .and_then(|provider| provider.default_model)
    }

    /// Merges fresh dynamic discovery ahead of static offline entries.
    ///
    /// Fresh models win by slug; static entries fill gaps so the UI can open
    /// instantly before any probe runs.
    pub fn merge_models(
        &self,
        driver: &DriverKind,
        fresh: Vec<ModelDescriptor>,
    ) -> Vec<ModelDescriptor> {
        let fallback = self.models(driver);
        merge_model_lists(fresh, fallback)
    }

    /// Enriches already-discovered models with static metadata from the manifest
    /// without injecting any undiscovered slugs.
    pub fn enrich_models(
        &self,
        driver: &DriverKind,
        models: Vec<ModelDescriptor>,
    ) -> Vec<ModelDescriptor> {
        let catalog = self.models(driver);
        let enriched = models
            .into_iter()
            .map(|mut model| {
                if let Some(meta) = catalog.iter().find(|entry| entry.slug == model.slug) {
                    if model.name.is_empty() || model.name == model.slug {
                        model.name = meta.name.clone();
                    }
                    if model.short_name.is_none() {
                        model.short_name = meta.short_name.clone();
                    }
                    if model.sub_provider.is_none() {
                        model.sub_provider = meta.sub_provider.clone();
                    }
                    if model.aliases.is_empty() {
                        model.aliases = meta.aliases.clone();
                    }
                    if model.badge.is_none() {
                        model.badge = meta.badge.clone();
                    }
                    model.is_legacy = model.is_legacy || meta.is_legacy;
                    if model.context_window.is_none() {
                        model.context_window = meta.context_window;
                    }
                    if model.option_descriptors.is_empty() {
                        model.option_descriptors = meta.option_descriptors.clone();
                    }
                }
                model
            })
            .collect();
        merge_model_lists(enriched, Vec::new())
    }

    /// Path used by future remote refresh writers.
    pub fn cache_path(base: &Path) -> PathBuf {
        base.join("model-manifest.json")
    }
}

/// Merges `fresh` (probe result) before `fallback` (offline manifest), deduped by slug.
pub fn merge_model_lists(
    fresh: Vec<ModelDescriptor>,
    fallback: Vec<ModelDescriptor>,
) -> Vec<ModelDescriptor> {
    let mut seen = std::collections::HashSet::new();
    let mut merged = Vec::with_capacity(fresh.len() + fallback.len());
    for model in fresh {
        if seen.insert(model.slug.clone()) {
            merged.push(model);
        }
    }
    for model in fallback {
        if seen.insert(model.slug.clone()) {
            merged.push(model);
        }
    }
    merged
}

fn parse_manifest(raw: &str, app_version: &str) -> Result<ManifestEnvelope, ProviderServiceError> {
    let manifest: ManifestEnvelope = serde_json::from_str(raw)?;
    if manifest.version != 1 {
        return Err(ProviderServiceError::invalid(format!(
            "unsupported model manifest version {}",
            manifest.version
        )));
    }
    if let Some(minimum) = manifest.minimum_app_version.as_deref() {
        let minimum = Version::parse(minimum).map_err(|error| {
            ProviderServiceError::invalid(format!("invalid minimumAppVersion: {error}"))
        })?;
        let current = Version::parse(app_version).map_err(|error| {
            ProviderServiceError::invalid(format!("invalid app version: {error}"))
        })?;
        if current < minimum {
            return Err(ProviderServiceError::invalid(format!(
                "model manifest requires app version {minimum}, current is {current}"
            )));
        }
    }
    for provider in manifest.providers.values() {
        let mut slugs = std::collections::HashSet::new();
        for model in &provider.models {
            if model.slug.trim().is_empty() {
                return Err(ProviderServiceError::invalid(
                    "model manifest contains an empty model slug",
                ));
            }
            if !slugs.insert(model.slug.as_str()) {
                return Err(ProviderServiceError::invalid(format!(
                    "model manifest contains duplicate slug '{}'",
                    model.slug
                )));
            }
        }
        if let Some(default_model) = provider.default_model.as_deref() {
            if !slugs.contains(default_model) {
                return Err(ProviderServiceError::invalid(format!(
                    "model manifest default '{default_model}' is not listed"
                )));
            }
        }
    }
    Ok(manifest)
}

fn empty_manifest() -> ManifestEnvelope {
    ManifestEnvelope {
        version: 1,
        updated_at: None,
        minimum_app_version: None,
        providers: BTreeMap::new(),
    }
}

fn updated_at_millis(manifest: &ManifestEnvelope) -> i64 {
    parse_updated_at(manifest)
        .map(|value| value.timestamp_millis())
        .unwrap_or(0)
}

fn parse_updated_at(manifest: &ManifestEnvelope) -> Option<DateTime<Utc>> {
    manifest
        .updated_at
        .as_deref()
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|value| value.with_timezone(&Utc))
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
