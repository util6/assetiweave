//! Read-only JSON cache for the full remote reference price catalog.
//!
//! The several-thousand-row remote catalog (LiteLLM / OpenRouter) deliberately never
//! enters SQLite. It lives as a single JSON file under the app data directory:
//!
//! ```text
//! <db_path parent>/cache/pricing/remote_reference_catalog.json
//! ```
//!
//! - Corrupt or missing file degrades to an empty catalog, never an error.
//! - Writes are atomic: same-directory `.tmp` file then `rename`.
//! - A process-wide copy is reused while the file mtime is unchanged.

use super::pricing_fetcher::TieredFetchOutcome;
use super::pricing_source::PricingCatalogSource;
use crate::pricing::pricing::RemoteReferenceEntry;
use asset_core::contracts::{InfraError, InfraResult};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Cooldown window (seconds) before a new remote fetch is allowed. Default: 1 hour.
pub const PRICING_CACHE_COOLDOWN_SECS: i64 = 3600;
pub const PRICING_CACHE_SCHEMA_VERSION: u32 = 2;
pub const PRICING_CACHE_DIR: &str = "cache/pricing";
pub const PRICING_CACHE_FILE_NAME: &str = "remote_reference_catalog.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RemoteReferenceCatalog {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub catalog_version: String,
    #[serde(default)]
    pub fetched_at: String,
    #[serde(default)]
    pub entries: Vec<RemoteReferenceEntry>,
}

impl Default for RemoteReferenceCatalog {
    fn default() -> Self {
        Self {
            schema_version: PRICING_CACHE_SCHEMA_VERSION,
            channel: String::new(),
            catalog_version: String::new(),
            fetched_at: String::new(),
            entries: Vec::new(),
        }
    }
}

impl RemoteReferenceCatalog {
    pub fn fetched_at(&self) -> Option<DateTime<Utc>> {
        let trimmed = self.fetched_at.trim();
        if trimmed.is_empty() {
            return None;
        }
        DateTime::parse_from_rfc3339(trimmed)
            .map(|dt| dt.with_timezone(&Utc))
            .ok()
    }

    /// True while the cache is still inside its cooldown window (remote fetch forbidden).
    pub fn is_within_cooldown(&self, now: DateTime<Utc>, cooldown: Duration) -> bool {
        self.fetched_at()
            .is_some_and(|fetched| now.signed_duration_since(fetched) < cooldown)
    }
}

struct CachedCatalog {
    mtime: Option<SystemTime>,
    catalog: Arc<RemoteReferenceCatalog>,
}

fn process_cache() -> &'static Mutex<HashMap<PathBuf, CachedCatalog>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedCatalog>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub struct PricingCache {
    path: PathBuf,
}

impl PricingCache {
    /// `<db_path parent>/cache/pricing/remote_reference_catalog.json`.
    #[allow(dead_code)]
    pub fn for_db_path(db_path: &Path) -> Self {
        Self::for_db_path_and_source(db_path, &PricingCatalogSource::default())
    }

    /// Source-scoped catalog cache: default source keeps the legacy path, while
    /// custom sources use `remote_reference_catalog.<scope>.json` so switching
    /// sources never mixes caches or cooldown windows.
    pub fn for_db_path_and_source(db_path: &Path, source: &PricingCatalogSource) -> Self {
        let dir = db_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join(PRICING_CACHE_DIR);
        let file_name = match source.cache_scope_key() {
            Some(scope) => format!("remote_reference_catalog.{scope}.json"),
            None => PRICING_CACHE_FILE_NAME.to_string(),
        };
        Self {
            path: dir.join(file_name),
        }
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads the cache. Missing, unreadable or corrupt files yield an empty catalog.
    pub fn load(&self) -> Arc<RemoteReferenceCatalog> {
        let mtime = fs::metadata(&self.path)
            .and_then(|meta| meta.modified())
            .ok();

        if let Ok(guard) = process_cache().lock() {
            if let Some(cached) = guard.get(&self.path) {
                if cached.mtime.is_some() && cached.mtime == mtime {
                    if cached.catalog.schema_version < PRICING_CACHE_SCHEMA_VERSION {
                        return Arc::new(RemoteReferenceCatalog::default());
                    }
                    return cached.catalog.clone();
                }
            }
        }

        let Some(mtime) = mtime else {
            return Arc::new(RemoteReferenceCatalog::default());
        };
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return Arc::new(RemoteReferenceCatalog::default());
        };
        let Ok(catalog) = serde_json::from_str::<RemoteReferenceCatalog>(&raw) else {
            return Arc::new(RemoteReferenceCatalog::default());
        };
        if catalog.schema_version < PRICING_CACHE_SCHEMA_VERSION {
            return Arc::new(RemoteReferenceCatalog::default());
        }

        let catalog = Arc::new(catalog);
        if let Ok(mut guard) = process_cache().lock() {
            guard.insert(
                self.path.clone(),
                CachedCatalog {
                    mtime: Some(mtime),
                    catalog: catalog.clone(),
                },
            );
        }
        catalog
    }

    /// Atomically persists the catalog: write a unique same-directory `.tmp` file,
    /// sync it, then rename it over the destination path.
    pub fn save_atomic(&self, catalog: &RemoteReferenceCatalog) -> InfraResult<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = self
            .path
            .with_extension(format!("json.{}.tmp", uuid::Uuid::new_v4().simple()));
        let data = serde_json::to_vec_pretty(catalog)
            .map_err(|e| InfraError::External(format!("serialize pricing cache: {e}")))?;
        let write_result = (|| -> InfraResult<()> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(&data)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, &self.path)?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        let mtime = fs::metadata(&self.path)
            .and_then(|meta| meta.modified())
            .ok();
        if let Ok(mut guard) = process_cache().lock() {
            if catalog.schema_version >= PRICING_CACHE_SCHEMA_VERSION {
                guard.insert(
                    self.path.clone(),
                    CachedCatalog {
                        mtime,
                        catalog: Arc::new(catalog.clone()),
                    },
                );
            } else {
                guard.remove(&self.path);
            }
        }
        Ok(())
    }

    /// Persists a fetch outcome cleanly: downgraded attempts preserve previously
    /// cached entries while advancing `fetched_at` for cooldown tracking; fresh
    /// fetches overwrite the disk cache atomically.
    pub fn record_fetch_outcome(
        &self,
        outcome: &TieredFetchOutcome,
        now_rfc3339: &str,
    ) -> InfraResult<()> {
        let channel_str = outcome.channel.as_str().to_string();
        let catalog = if outcome.downgraded {
            let previous = self.load();
            RemoteReferenceCatalog {
                schema_version: PRICING_CACHE_SCHEMA_VERSION,
                channel: if previous.channel.trim().is_empty() {
                    channel_str
                } else {
                    previous.channel.clone()
                },
                catalog_version: if previous.catalog_version.trim().is_empty() {
                    outcome.catalog_version.clone()
                } else {
                    previous.catalog_version.clone()
                },
                fetched_at: now_rfc3339.to_string(),
                entries: previous.entries.clone(),
            }
        } else {
            RemoteReferenceCatalog {
                schema_version: PRICING_CACHE_SCHEMA_VERSION,
                channel: channel_str,
                catalog_version: outcome.catalog_version.clone(),
                fetched_at: now_rfc3339.to_string(),
                entries: outcome.entries.clone(),
            }
        };
        self.save_atomic(&catalog)
    }
}

#[cfg(test)]
#[path = "pricing_cache_tests.rs"]
mod tests;
