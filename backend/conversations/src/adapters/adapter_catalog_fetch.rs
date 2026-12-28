use asset_core::contracts::{AppError, AppResult};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::env;

use crate::model::{
    ConversationAdapterCatalogRelease, ConversationAdapterPackageRecordKind,
    ConversationAdapterReleaseChannel,
};
use chrono::Duration;
use semver::{Version, VersionReq};
use std::collections::HashSet;
use std::path::Path;

/// Published adapter catalog index.
///
/// The plugin registry is its own repository; the core binary ships **no**
/// catalog document. Everything the market shows comes from this URL, from the
/// on-disk ETag cache, or from an explicitly supplied local source directory.
pub const DEFAULT_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/util6/assetiweave-plugins/main/index.json";

/// Environment override for the catalog URL (highest-priority non-explicit source).
pub const CATALOG_URL_ENV: &str = "ASSETIWEAVE_PLUGIN_CATALOG_URL";

/// Environment override pointing at a local plugin source directory.
pub const CATALOG_SOURCE_DIR_ENV: &str = "ASSETIWEAVE_PLUGIN_SOURCE_DIR";

/// Registry document read from a local source directory.
pub const LOCAL_CATALOG_INDEX_FILE: &str = plugin_manager::LOCAL_SOURCE_DOCUMENT_FILE;

pub const CATALOG_CACHE_MAX_AGE_HOURS: i64 = 24;

#[derive(Debug, Deserialize)]
pub struct AdapterCatalogIndex {
    pub schema_version: u32,
    pub packages: Vec<AdapterCatalogPackageIndex>,
}

#[derive(Debug, Deserialize)]
pub struct AdapterCatalogPackageIndex {
    pub package_id: String,
    pub stable_version: Option<String>,
    pub beta_version: Option<String>,
    pub history_url: String,
}

#[derive(Debug, Deserialize)]
pub struct AdapterCatalogHistory {
    pub schema_version: u32,
    pub package_id: String,
    pub adapter_id: String,
    pub name: String,
    pub publisher: String,
    pub record_kind: ConversationAdapterPackageRecordKind,
    #[serde(default = "default_package_manifest_file")]
    pub package_manifest_file: String,
    #[serde(default = "default_adapter_manifest_file")]
    pub adapter_manifest_file: String,
    pub releases: Vec<AdapterCatalogRelease>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AdapterCatalogRelease {
    pub version: String,
    pub channel: ConversationAdapterReleaseChannel,
    pub released_at: Option<String>,
    pub core_compatibility: String,
    pub artifact_url: String,
    pub artifact_size: Option<i64>,
    pub artifact_sha256: String,
    pub changelog_markdown: String,
    #[serde(default)]
    pub breaking_change: bool,
    pub runtime_protocol: String,
    pub adapter_manifest: Option<Value>,
    pub source: Option<AdapterCatalogSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdapterCatalogSource {
    #[serde(rename = "type")]
    kind: AdapterCatalogSourceKind,
    url: String,
    #[serde(default)]
    branch: Option<String>,
    #[serde(default)]
    path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterCatalogSourceKind {
    Github,
    ArtifactZip,
    LocalDirectory,
}

impl AdapterCatalogRelease {
    pub fn into_model(
        self,
        catalog_url: &str,
        history: &AdapterCatalogHistory,
        etag: Option<String>,
        fetched_at: &str,
    ) -> AppResult<ConversationAdapterCatalogRelease> {
        Ok(ConversationAdapterCatalogRelease {
            catalog_url: catalog_url.to_string(),
            package_id: history.package_id.clone(),
            adapter_id: history.adapter_id.clone(),
            name: history.name.clone(),
            publisher: history.publisher.clone(),
            version: self.version,
            channel: self.channel,
            released_at: self.released_at,
            core_compatibility: self.core_compatibility,
            artifact_url: self.artifact_url,
            artifact_size: self.artifact_size,
            artifact_sha256: self.artifact_sha256,
            changelog_markdown: self.changelog_markdown,
            breaking_change: self.breaking_change,
            runtime_protocol: self.runtime_protocol,
            record_kind: history.record_kind,
            package_manifest_file: history.package_manifest_file.clone(),
            adapter_manifest_file: history.adapter_manifest_file.clone(),
            adapter_manifest_json: self
                .adapter_manifest
                .map(|value| serde_json::to_string(&value))
                .transpose()
                .map_err(|error| AppError::Validation(error.to_string()))?,
            source_json: self
                .source
                .map(|source| serde_json::to_string(&source))
                .transpose()
                .map_err(|error| AppError::Validation(error.to_string()))?,
            etag,
            fetched_at: fetched_at.to_string(),
            // #339：四态与来源由市场读路径在返回前填充。
            update_status: None,
            install_source: None,
        })
    }
}

/// Explicit catalog URL, or [`DEFAULT_CATALOG_URL`] when none was supplied.
///
/// This normalizes a *setting* value; it deliberately ignores the environment so
/// callers that compare against the default keep a stable answer. Use
/// [`resolve_adapter_catalog_source`] for the full precedence chain.
#[allow(dead_code)]
pub fn normalized_catalog_url(value: Option<&str>) -> String {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_CATALOG_URL)
        .to_string()
}

/// Resolves which document the catalog should be read from.
///
/// Precedence, highest first:
///
/// 1. an explicit `catalog_url` (CLI flag, settings row, request parameter),
/// 2. an explicit `source_dir` — developer mode pointing at a checked-out
///    plugin repository,
/// 3. [`CATALOG_URL_ENV`],
/// 4. [`CATALOG_SOURCE_DIR_ENV`],
/// 5. [`DEFAULT_CATALOG_URL`].
///
/// A source directory is expanded (including `~`) and normalized to the
/// `index.json` inside it, so the index and its relative history URLs resolve
/// against the directory rather than its parent.
pub fn resolve_adapter_catalog_source(
    catalog_url: Option<&str>,
    source_dir: Option<&str>,
) -> AppResult<String> {
    resolve_adapter_catalog_source_with_env(catalog_url, source_dir, &process_env)
}

fn trim_non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

// Explicit host/env/process boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn process_env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

fn resolve_adapter_catalog_source_with_env(
    catalog_url: Option<&str>,
    source_dir: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> AppResult<String> {
    if let Some(url) = trim_non_empty(catalog_url) {
        return Ok(url.to_string());
    }
    if let Some(dir) = trim_non_empty(source_dir) {
        return catalog_source_in_directory(dir);
    }
    if let Some(url) = env(CATALOG_URL_ENV)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return Ok(url);
    }
    if let Some(dir) = env(CATALOG_SOURCE_DIR_ENV)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return catalog_source_in_directory(&dir);
    }
    Ok(DEFAULT_CATALOG_URL.to_string())
}

fn catalog_source_in_directory(raw: &str) -> AppResult<String> {
    let path = asset_core::host::path_utils::expand_path(raw)?;
    if !path.is_dir() {
        return Err(AppError::Validation(format!(
            "conversation adapter catalog source directory was not found: {}",
            path.display()
        )));
    }
    Ok(path
        .join(LOCAL_CATALOG_INDEX_FILE)
        .to_string_lossy()
        .to_string())
}

pub fn resolve_catalog_document_url(index_url: &str, history_url: &str) -> AppResult<String> {
    if history_url.starts_with("https://") || history_url.starts_with("http://") {
        return Ok(history_url.to_string());
    }
    if index_url.starts_with("https://") || index_url.starts_with("http://") {
        return url::Url::parse(index_url)
            .and_then(|url| url.join(history_url))
            .map(|url| url.to_string())
            .map_err(|error| {
                AppError::Validation(format!(
                    "resolve adapter catalog history URL failed: {error}"
                ))
            });
    }
    let index_path = asset_core::host::path_utils::expand_path(index_url)?;
    Ok(index_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(history_url)
        .to_string_lossy()
        .to_string())
}

pub fn validate_adapter_catalog_index(index: &AdapterCatalogIndex) -> AppResult<()> {
    if index.schema_version != 2 {
        return Err(AppError::Validation(
            "conversation adapter Catalog index schema_version must be 2".to_string(),
        ));
    }
    let mut ids = HashSet::new();
    for package in &index.packages {
        validate_catalog_package_id(&package.package_id)?;
        if !ids.insert(package.package_id.clone()) {
            return Err(AppError::Validation(format!(
                "duplicate adapter catalog package: {}",
                package.package_id
            )));
        }
        if package.history_url.trim().is_empty() {
            return Err(AppError::Validation(format!(
                "adapter catalog history URL is required: {}",
                package.package_id
            )));
        }
        for version in [
            package.stable_version.as_deref(),
            package.beta_version.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            Version::parse(version).map_err(|error| {
                AppError::Validation(format!(
                    "adapter catalog latest version must be SemVer ({version}): {error}"
                ))
            })?;
        }
    }
    Ok(())
}

pub fn validate_adapter_catalog_history(
    package: &AdapterCatalogPackageIndex,
    history: &AdapterCatalogHistory,
) -> AppResult<()> {
    if history.schema_version != 2 || history.package_id != package.package_id {
        return Err(AppError::Validation(format!(
            "adapter catalog history identity mismatch: {}",
            package.package_id
        )));
    }
    let mut versions = HashSet::new();
    for release in &history.releases {
        Version::parse(&release.version).map_err(|error| {
            AppError::Validation(format!(
                "adapter catalog release version must be SemVer ({}): {error}",
                release.version
            ))
        })?;
        VersionReq::parse(&release.core_compatibility).map_err(|error| {
            AppError::Validation(format!(
                "adapter catalog Core compatibility is invalid ({}): {error}",
                release.version
            ))
        })?;
        if !versions.insert(release.version.clone()) {
            return Err(AppError::Validation(format!(
                "duplicate adapter catalog release: {}@{}",
                history.package_id, release.version
            )));
        }
        // Retain "stdio-ndjson-v1" here only to parse immutable historical catalog entries.
        if !matches!(
            release.runtime_protocol.as_str(),
            "embedded-js" | "stdio-ndjson-v1"
        ) {
            return Err(AppError::Validation(format!(
                "unsupported adapter catalog runtime protocol: {}",
                release.runtime_protocol
            )));
        }
        if release.artifact_url.trim().is_empty()
            || release.artifact_sha256.len() != 64
            || !release
                .artifact_sha256
                .chars()
                .all(|value| value.is_ascii_hexdigit())
        {
            return Err(AppError::Validation(format!(
                "adapter catalog artifact metadata is invalid: {}@{}",
                history.package_id, release.version
            )));
        }
    }
    for (channel, expected) in [
        (
            ConversationAdapterReleaseChannel::Stable,
            package.stable_version.as_deref(),
        ),
        (
            ConversationAdapterReleaseChannel::Beta,
            package.beta_version.as_deref(),
        ),
    ] {
        if let Some(expected) = expected {
            if !history
                .releases
                .iter()
                .any(|release| release.channel == channel && release.version == expected)
            {
                return Err(AppError::Validation(format!(
                    "adapter catalog latest channel version is missing: {}@{}",
                    history.package_id, expected
                )));
            }
        }
    }
    Ok(())
}

pub fn validate_catalog_package_id(value: &str) -> AppResult<()> {
    if value.is_empty()
        || value == "."
        || value == ".."
        || !value.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_' | '.')
        })
    {
        Err(AppError::Validation(format!(
            "adapter catalog package_id is unsafe: {value}"
        )))
    } else {
        Ok(())
    }
}

pub fn release_is_core_compatible(release: &ConversationAdapterCatalogRelease) -> bool {
    VersionReq::parse(&release.core_compatibility)
        .ok()
        .zip(Version::parse(env!("CARGO_PKG_VERSION")).ok())
        .is_some_and(|(requirement, current)| requirement.matches(&current))
}

#[allow(dead_code)]
pub fn semver_is_newer(candidate: &str, current: &str) -> bool {
    Version::parse(candidate)
        .ok()
        .zip(Version::parse(current).ok())
        .is_some_and(|(candidate, current)| candidate > current)
}

pub fn sort_releases_newest_first(releases: &mut [ConversationAdapterCatalogRelease]) {
    releases.sort_by(|left, right| {
        let left = Version::parse(&left.version).ok();
        let right = Version::parse(&right.version).ok();
        right.cmp(&left)
    });
}

pub fn catalog_cache_is_stale(releases: &[ConversationAdapterCatalogRelease]) -> bool {
    releases
        .iter()
        .filter_map(|release| chrono::DateTime::parse_from_rfc3339(&release.fetched_at).ok())
        .max()
        .map(|fetched_at| {
            Utc::now().signed_duration_since(fetched_at.with_timezone(&Utc))
                > Duration::hours(CATALOG_CACHE_MAX_AGE_HOURS)
        })
        .unwrap_or(true)
}

pub fn default_package_manifest_file() -> String {
    "conversation-adapter-package.json".to_string()
}

pub fn default_adapter_manifest_file() -> String {
    "conversation-adapter.json".to_string()
}
