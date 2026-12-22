//! Declarative enablement list persisted at `$ASSETIWEAVE_HOME/plugins.json`.
//!
//! Enablement is a **declaration**, not derived state: the file says which plugin
//! ids the user wants active, and every surface (desktop, `aiwc`, task pipeline)
//! reads the same list instead of keeping its own column. The on-disk contract:
//!
//! ```json
//! { "schemaVersion": 1, "enabledPlugins": ["com.assetiweave.antigravity-session"] }
//! ```
//!
//! Guarantees:
//!
//! - **Absent or blank file is an empty state, never an error.** First run must
//!   not need a bootstrap step.
//! - **Ids are normalized and deduplicated on read.** `io.github.util6.*` and
//!   `com.assetiweave.*` name the same plugin, so they collapse into one branded
//!   entry (see [`crate::brand_id`]).
//! - **Writes are atomic.** The list goes to a sibling temp file, is flushed, and
//!   is then `rename(2)`d over the target, so a crash mid-write leaves either the
//!   old list or the new one — a reader never observes a half-written file.
//! - **A newer `schemaVersion` is refused, not downgraded.** Rewriting a file
//!   written by a newer build would silently drop fields this build cannot see.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::brand_id::normalize_plugin_id;
use crate::error::PluginError;

/// File name of the declarative enablement list, inside `$ASSETIWEAVE_HOME`.
pub const PLUGINS_FILE_NAME: &str = "plugins.json";

/// Schema version this build writes and understands.
pub const ENABLED_PLUGINS_SCHEMA_VERSION: u32 = 1;

/// Monotonic suffix so two concurrent writes never pick the same temp name.
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The set of plugin ids the user wants enabled.
///
/// Ids are always stored in their branded `com.assetiweave.*` form and in first
/// seen order; the type never exposes a mutable handle to the list, so it cannot
/// silently accumulate duplicates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnabledPlugins {
    schema_version: u32,
    enabled_plugins: Vec<String>,
}

impl Default for EnabledPlugins {
    fn default() -> Self {
        Self {
            schema_version: ENABLED_PLUGINS_SCHEMA_VERSION,
            enabled_plugins: Vec::new(),
        }
    }
}

impl EnabledPlugins {
    /// An empty list at the current schema version.
    pub fn new() -> Self {
        Self::default()
    }

    /// Schema version this state is written with.
    pub fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Enabled ids, normalized and deduplicated.
    pub fn ids(&self) -> &[String] {
        &self.enabled_plugins
    }

    /// Whether `id` is enabled. Accepts either brand or legacy spelling.
    pub fn is_enabled(&self, id: &str) -> bool {
        let normalized = normalize_plugin_id(id);
        self.enabled_plugins
            .iter()
            .any(|existing| existing == normalized.as_ref())
    }

    /// Adds `id`, normalizing it first.
    ///
    /// Enabling an already-enabled id (in either spelling) is a no-op, so calling
    /// this repeatedly converges on one entry.
    pub fn enable(&mut self, id: &str) -> Result<(), PluginError> {
        let normalized = validated_id(id)?;
        if !self.enabled_plugins.contains(&normalized) {
            self.enabled_plugins.push(normalized);
        }
        Ok(())
    }

    /// Removes `id`, returning whether it was present.
    pub fn disable(&mut self, id: &str) -> bool {
        let normalized = normalize_plugin_id(id);
        let before = self.enabled_plugins.len();
        self.enabled_plugins
            .retain(|existing| existing != normalized.as_ref());
        self.enabled_plugins.len() != before
    }
}

/// Reads and writes `$ASSETIWEAVE_HOME/plugins.json`.
#[derive(Debug, Clone)]
pub struct EnabledPluginsStore {
    home: PathBuf,
}

impl EnabledPluginsStore {
    /// Store rooted at an explicit `$ASSETIWEAVE_HOME`.
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    /// Store rooted at `$ASSETIWEAVE_HOME`, falling back to `~/.assetiweave`.
    ///
    /// Tests must point `ASSETIWEAVE_HOME` at a temporary directory so the real
    /// user home is never touched.
    // Explicit host env boundary: enabled-store root resolution entrypoint (ADR-0029 T05).
    #[allow(clippy::disallowed_methods)]
    pub fn from_env() -> Result<Self, PluginError> {
        if let Some(home) = std::env::var_os("ASSETIWEAVE_HOME").filter(|value| !value.is_empty()) {
            return Ok(Self::new(home));
        }
        let home = dirs::home_dir().ok_or_else(|| {
            PluginError::invalid_input("ASSETIWEAVE_HOME", "cannot resolve a home directory")
        })?;
        Ok(Self::new(home.join(".assetiweave")))
    }

    /// Root directory of the store.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Full path of `plugins.json`.
    pub fn path(&self) -> PathBuf {
        self.home.join(PLUGINS_FILE_NAME)
    }

    /// Loads the list, treating an absent or blank file as empty.
    pub async fn load(&self) -> Result<EnabledPlugins, PluginError> {
        let path = self.path();
        let raw = match tokio::fs::read(&path).await {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(EnabledPlugins::default())
            }
            Err(error) => return Err(PluginError::disk_io(&path, error.to_string())),
        };
        if raw.iter().all(u8::is_ascii_whitespace) {
            return Ok(EnabledPlugins::default());
        }
        let parsed: RawEnabledPlugins = serde_json::from_slice(&raw)
            .map_err(|error| PluginError::corrupt_state(&path, error.to_string()))?;
        parsed.validate()
    }

    /// Persists the list atomically, creating the home directory if needed.
    pub async fn save(&self, plugins: &EnabledPlugins) -> Result<(), PluginError> {
        let path = self.path();
        let mut encoded = serde_json::to_vec_pretty(plugins)
            .map_err(|error| PluginError::invalid_input("plugins.json", error.to_string()))?;
        encoded.push(b'\n');
        write_atomically(&path, &encoded).await
    }

    /// Reads the list, sets one id's state, and writes it back.
    ///
    /// Returns the persisted state so the caller can render it without a second
    /// read.
    pub async fn set_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<EnabledPlugins, PluginError> {
        let mut plugins = self.load().await?;
        if enabled {
            plugins.enable(id)?;
        } else {
            plugins.disable(id);
        }
        self.save(&plugins).await?;
        Ok(plugins)
    }
}

/// Wire shape as written to disk; kept separate from [`EnabledPlugins`] so reads
/// can be tolerant (`schemaVersion` / `enabledPlugins` may both be absent) while
/// writes stay strict.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEnabledPlugins {
    #[serde(default = "current_schema_version")]
    schema_version: u32,
    #[serde(default)]
    enabled_plugins: Vec<String>,
}

impl RawEnabledPlugins {
    fn validate(self) -> Result<EnabledPlugins, PluginError> {
        if self.schema_version != ENABLED_PLUGINS_SCHEMA_VERSION {
            return Err(PluginError::unsupported_schema(
                self.schema_version,
                ENABLED_PLUGINS_SCHEMA_VERSION,
            ));
        }
        let mut enabled_plugins: Vec<String> = Vec::with_capacity(self.enabled_plugins.len());
        for candidate in self.enabled_plugins {
            if candidate.trim().is_empty() {
                continue;
            }
            let normalized = validated_id(&candidate)?;
            if !enabled_plugins.contains(&normalized) {
                enabled_plugins.push(normalized);
            }
        }
        Ok(EnabledPlugins {
            schema_version: self.schema_version,
            enabled_plugins,
        })
    }
}

fn current_schema_version() -> u32 {
    ENABLED_PLUGINS_SCHEMA_VERSION
}

/// Normalizes `raw` and rejects ids that could become a path or smuggle bytes.
fn validated_id(raw: &str) -> Result<String, PluginError> {
    let normalized = normalize_plugin_id(raw).into_owned();
    if normalized.is_empty() {
        return Err(PluginError::invalid_input(
            "id",
            "plugin id must not be empty",
        ));
    }
    if normalized == "." || normalized == ".." {
        return Err(PluginError::invalid_input(
            "id",
            "plugin id must not be a traversal segment",
        ));
    }
    if normalized
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err(PluginError::invalid_input(
            "id",
            format!("`{normalized}` must not contain path separators or control characters"),
        ));
    }
    Ok(normalized)
}

/// Writes `bytes` to `path` via a sibling temp file, an `fsync`, and a rename.
async fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), PluginError> {
    let directory = path.parent().unwrap_or_else(|| Path::new("."));
    tokio::fs::create_dir_all(directory)
        .await
        .map_err(|error| PluginError::disk_io(directory, error.to_string()))?;
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| PLUGINS_FILE_NAME.to_string());
    let temp_path = directory.join(format!(
        ".{file_name}.{}-{}.tmp",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    let staged = stage(&temp_path, bytes).await;
    if let Err(error) = staged {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return Err(error);
    }
    if let Err(error) = tokio::fs::rename(&temp_path, path).await {
        let _ = tokio::fs::remove_file(&temp_path).await;
        return Err(PluginError::disk_io(path, error.to_string()));
    }
    // Make the rename itself durable. Best effort: the data files are already
    // flushed, and a failed directory sync must not fail an otherwise valid save.
    if let Ok(handle) = tokio::fs::File::open(directory).await {
        let _ = handle.sync_all().await;
    }
    Ok(())
}

async fn stage(temp_path: &Path, bytes: &[u8]) -> Result<(), PluginError> {
    let mut file = tokio::fs::File::create(temp_path)
        .await
        .map_err(|error| PluginError::disk_io(temp_path, error.to_string()))?;
    file.write_all(bytes)
        .await
        .map_err(|error| PluginError::disk_io(temp_path, error.to_string()))?;
    file.sync_all()
        .await
        .map_err(|error| PluginError::disk_io(temp_path, error.to_string()))
}

#[cfg(test)]
#[path = "enabled_store_tests.rs"]
mod tests;
