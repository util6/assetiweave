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

use crate::backend::domain::conversations::pricing::RemoteReferenceEntry;
use crate::backend::infrastructure::{InfraError, InfraResult};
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
pub const PRICING_CACHE_SCHEMA_VERSION: u32 = 1;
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
    pub fn for_db_path(db_path: &Path) -> Self {
        let dir = db_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join(PRICING_CACHE_DIR);
        Self {
            path: dir.join(PRICING_CACHE_FILE_NAME),
        }
    }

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

    /// Atomically persists the catalog: write `<file>.tmp` in the same directory, then rename.
    pub fn save_atomic(&self, catalog: &RemoteReferenceCatalog) -> InfraResult<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = self.path.with_extension("json.tmp");
        let data = serde_json::to_vec_pretty(catalog)
            .map_err(|e| InfraError::External(format!("serialize pricing cache: {e}")))?;
        {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(&data)?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, &self.path)?;

        let mtime = fs::metadata(&self.path)
            .and_then(|meta| meta.modified())
            .ok();
        if let Ok(mut guard) = process_cache().lock() {
            guard.insert(
                self.path.clone(),
                CachedCatalog {
                    mtime,
                    catalog: Arc::new(catalog.clone()),
                },
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "pricing_cache_tests.rs"]
mod tests;
