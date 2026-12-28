//! Host-owned shared `wrappers/` runtime materialization and directory-based discovery.
//!
//! All files under `builtin-assets/adapters/wrappers/` are automatically discovered and bundled
//! at compile time by `backend/conversations/build.rs` (zero hardcoded wrapper ID list).
//! On disk, the authoritative location is `$ASSETIWEAVE_HOME/conversation-adapters/wrappers/`;
//! bundled files are only released when missing so user/developer hot-updates remain authoritative.

use super::wrapper_orchestrator::ActiveWrapperPackage;
use crate::adapters::runner::external_manifest::{
    ensure_not_wrapper_stream_adapter_id, validate_manifest_shape,
};
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntimeKind,
};
use asset_core::contracts::infra_error::{InfraError, InfraResult};
use asset_core::runtime::app_settings::conversation_adapter_dir;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

include!(concat!(env!("OUT_DIR"), "/wrappers_bundle.rs"));

pub const WRAPPERS_RUNTIME_DIR_NAME: &str = "wrappers";

static WRAPPERS_MATERIALIZE_LOCK: Mutex<()> = Mutex::new(());

fn lock_materialization() -> InfraResult<std::sync::MutexGuard<'static, ()>> {
    WRAPPERS_MATERIALIZE_LOCK
        .lock()
        .map_err(|_| InfraError::external("wrappers runtime materialization lock poisoned"))
}

/// Resolve `$ASSETIWEAVE_HOME/conversation-adapters/wrappers/`.
pub fn wrappers_runtime_dir() -> InfraResult<PathBuf> {
    Ok(conversation_adapter_dir()?.join(WRAPPERS_RUNTIME_DIR_NAME))
}

/// Ensure missing bundled `wrappers/` files exist in the managed user directory.
pub fn ensure_wrappers_runtime_scripts() -> InfraResult<PathBuf> {
    let root = wrappers_runtime_dir()?;
    ensure_wrappers_runtime_scripts_at(&root)
}

/// Ensure missing bundled `wrappers/` files exist under `root`.
pub fn ensure_wrappers_runtime_scripts_at(root: &Path) -> InfraResult<PathBuf> {
    let _guard = lock_materialization()?;
    materialize_wrappers_runtime_scripts_at(root)
}

fn parse_manifest_version(bytes: &[u8]) -> Option<semver::Version> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let version = value.get("version")?.as_str()?.trim();
    semver::Version::parse(version).ok()
}

/// Release missing bundled `wrappers/` files into `root`, and upgrade wrapper
/// directories whose on-disk manifest semver is strictly older than the bundled copy.
/// Existing files with equal, newer, or unparseable versions remain untouched so
/// user/developer hot-updates stay authoritative.
pub fn materialize_wrappers_runtime_scripts_at(root: &Path) -> InfraResult<PathBuf> {
    fs::create_dir_all(root)?;

    let mut bundled_versions: HashMap<&str, semver::Version> = HashMap::new();
    for (rel_path, bytes) in BUNDLED_WRAPPERS_FILES {
        if let Some((wrapper_id, "conversation-adapter.json")) = rel_path.split_once('/') {
            if let Some(version) = parse_manifest_version(bytes) {
                bundled_versions.insert(wrapper_id, version);
            }
        }
    }

    let mut upgrade_wrappers: HashSet<&str> = HashSet::new();
    for (wrapper_id, bundled_ver) in &bundled_versions {
        let disk_manifest = root.join(wrapper_id).join("conversation-adapter.json");
        if let Ok(disk_bytes) = fs::read(&disk_manifest) {
            if let Some(disk_ver) = parse_manifest_version(&disk_bytes) {
                if disk_ver < *bundled_ver {
                    upgrade_wrappers.insert(wrapper_id);
                }
            }
        }
    }

    for (rel_path, bytes) in BUNDLED_WRAPPERS_FILES {
        let target = root.join(rel_path);
        let should_upgrade = rel_path
            .split_once('/')
            .is_some_and(|(wrapper_id, _)| upgrade_wrappers.contains(wrapper_id));
        if target.exists() && !should_upgrade {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, bytes)?;
    }
    Ok(root.to_path_buf())
}

/// Build the ordered wrapper search directories for a driver package.
///
/// Order: explicit override (if any) -> sibling `../wrappers` (when under `drivers/<id>`)
/// -> managed `$ASSETIWEAVE_HOME/conversation-adapters/wrappers` (materializing missing bundled files).
pub fn default_wrapper_search_dirs(
    driver_dir: &Path,
    explicit_wrappers_dir: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(explicit) = explicit_wrappers_dir {
        dirs.push(explicit.to_path_buf());
    }
    if let Some(parent) = driver_dir.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some("drivers") {
            if let Some(root) = parent.parent() {
                let sibling = root.join(WRAPPERS_RUNTIME_DIR_NAME);
                if sibling.is_dir() && !dirs.contains(&sibling) {
                    dirs.push(sibling);
                }
            }
        }
    }
    if explicit_wrappers_dir.is_none() {
        if let Ok(managed) = ensure_wrappers_runtime_scripts() {
            if !dirs.contains(&managed) {
                dirs.push(managed);
            }
        }
    } else if let Ok(managed) = wrappers_runtime_dir() {
        if managed.is_dir() && !dirs.contains(&managed) {
            dirs.push(managed);
        }
    }
    dirs
}

/// Discover matching embedded-JS wrapper packages for `driver_id` across ordered `search_dirs`.
///
/// Earlier directories take precedence when the same wrapper ID appears multiple times.
/// Results are sorted deterministically by wrapper ID.
pub fn discover_active_wrappers_for_driver_in_dirs(
    driver_id: &str,
    search_dirs: &[PathBuf],
) -> InfraResult<Vec<ActiveWrapperPackage>> {
    ensure_not_wrapper_stream_adapter_id(driver_id)?;
    let mut matched: Vec<ActiveWrapperPackage> = Vec::new();
    let mut seen_ids = HashSet::new();

    for wrappers_dir in search_dirs {
        if !wrappers_dir.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(wrappers_dir) else {
            continue;
        };
        let mut dir_entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        dir_entries.sort();

        for dir in dir_entries {
            if !dir.is_dir() {
                continue;
            }
            let manifest_path = dir.join("conversation-adapter.json");
            let Ok(text) = fs::read_to_string(&manifest_path) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_str::<ConversationAdapterManifest>(&text) else {
                continue;
            };
            if manifest.kind != Some(ConversationAdapterPluginKind::Wrapper) {
                continue;
            }
            if !manifest.wraps.iter().any(|target| target == driver_id) {
                continue;
            }
            if validate_manifest_shape(&manifest).is_err() {
                continue;
            }
            let Some(runtime) = manifest.runtime.as_ref() else {
                continue;
            };
            if runtime.kind != ConversationAdapterRuntimeKind::EmbeddedJs {
                continue;
            }
            let Ok(manifest_dir) = fs::canonicalize(&dir) else {
                continue;
            };
            if seen_ids.insert(manifest.id.clone()) {
                matched.push(ActiveWrapperPackage {
                    entry: runtime.entry.clone(),
                    manifest,
                    manifest_dir,
                });
            }
        }
    }

    matched.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(matched)
}

#[cfg(test)]
#[path = "wrappers_runtime_tests.rs"]
mod tests;
