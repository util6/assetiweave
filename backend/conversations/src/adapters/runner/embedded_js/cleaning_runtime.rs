//! Host-owned shared `cleaning/` core runtime materialization and recursive SHA-256 digest.
//!
//! All files under `builtin-assets/adapters/cleaning/` are automatically discovered and bundled
//! at compile time by `backend/conversations/build.rs` (zero hardcoded filename list).
//! On disk, the authoritative location is `$ASSETIWEAVE_HOME/conversation-adapters/cleaning/`;
//! bundled files are only released when missing so user/market edits remain authoritative.

use crate::adapters::runner::io_utils::hash_bytes;
use asset_core::contracts::infra_error::{InfraError, InfraResult};
use asset_core::runtime::app_settings::conversation_adapter_dir;
use serde_json::Value as JsonValue;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

include!(concat!(env!("OUT_DIR"), "/cleaning_core_bundle.rs"));

pub const CLEANING_RUNTIME_DIR_NAME: &str = "cleaning";
pub const CLEANING_PIPELINE_ENTRY: &str = "pipeline.mjs";
pub const CLEANING_REPROJECT_ENTRY: &str = "reproject.mjs";
pub const CLEANING_PROJECTOR_ENTRY: &str = "shell-projector.mjs";
pub const CLEANING_CONTINUATION_OVERRIDE_REL: &str = "adapter-rules/turn-continuation.json";

static CLEANING_MATERIALIZE_LOCK: Mutex<()> = Mutex::new(());

fn lock_materialization() -> InfraResult<std::sync::MutexGuard<'static, ()>> {
    CLEANING_MATERIALIZE_LOCK
        .lock()
        .map_err(|_| InfraError::external("cleaning runtime materialization lock poisoned"))
}

fn should_skip_digest_file(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db")
}

/// Resolve `$ASSETIWEAVE_HOME/conversation-adapters/cleaning/`.
pub fn cleaning_runtime_dir() -> InfraResult<PathBuf> {
    Ok(conversation_adapter_dir()?.join(CLEANING_RUNTIME_DIR_NAME))
}

/// Ensure missing bundled `cleaning/` files exist in the managed user directory.
pub fn ensure_cleaning_runtime_scripts() -> InfraResult<PathBuf> {
    let root = cleaning_runtime_dir()?;
    ensure_cleaning_runtime_scripts_at(&root)
}

/// Ensure missing bundled `cleaning/` files exist under `root`.
pub fn ensure_cleaning_runtime_scripts_at(root: &Path) -> InfraResult<PathBuf> {
    let _guard = lock_materialization()?;
    materialize_cleaning_runtime_scripts_at(root)
}

/// Release missing bundled `cleaning/` files into `root` without overwriting existing files.
pub fn materialize_cleaning_runtime_scripts_at(root: &Path) -> InfraResult<PathBuf> {
    fs::create_dir_all(root)?;
    for (rel_path, bytes) in BUNDLED_CLEANING_CORE_FILES {
        let target = root.join(rel_path);
        if target.exists() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, bytes)?;
    }
    Ok(root.to_path_buf())
}

/// Compute a deterministic recursive SHA-256 digest over every regular file inside `dir`,
/// sorted lexicographically by relative POSIX path.
pub fn compute_tree_sha256_digest(dir: &Path) -> InfraResult<String> {
    if !dir.is_dir() {
        return Err(InfraError::NotFound(format!(
            "directory not found for content digest: {}",
            dir.display()
        )));
    }
    let mut entries: Vec<(String, String)> = Vec::new();
    collect_tree_digests(dir, dir, &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut manifest = String::new();
    for (rel, file_hash) in entries {
        manifest.push_str(&rel);
        manifest.push(':');
        manifest.push_str(&file_hash);
        manifest.push('\n');
    }
    Ok(hash_bytes(manifest.as_bytes()))
}

fn collect_tree_digests(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, String)>,
) -> InfraResult<()> {
    let mut dir_entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    dir_entries.sort_by_key(|entry| entry.file_name());

    for entry in dir_entries {
        let path = entry.path();
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        if should_skip_digest_file(&name_str) {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_tree_digests(root, &path, out)?;
        } else if file_type.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|err| InfraError::external(err.to_string()))?
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let bytes = fs::read(&path)?;
            out.push((rel, hash_bytes(&bytes)));
        }
    }
    Ok(())
}

/// Recursive lexicographically sorted SHA-256 content digest of a `cleaning/` directory.
pub fn cleaning_core_content_digest(cleaning_dir: &Path) -> InfraResult<String> {
    compute_tree_sha256_digest(cleaning_dir)
}

/// Digest of the compile-time bundled `cleaning/` package (exact same format as disk digest).
pub fn bundled_cleaning_core_content_digest() -> String {
    let mut entries: Vec<(&str, String)> = BUNDLED_CLEANING_CORE_FILES
        .iter()
        .map(|(rel, bytes)| (*rel, hash_bytes(bytes)))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));

    let mut manifest = String::new();
    for (rel, file_hash) in entries {
        manifest.push_str(rel);
        manifest.push(':');
        manifest.push_str(&file_hash);
        manifest.push('\n');
    }
    hash_bytes(manifest.as_bytes())
}

/// Read optional user continuation override rules from `$ASSETIWEAVE_HOME`.
/// The JS `cleaning/` package is pure and never reads this file directly.
pub fn load_continuation_rules_override() -> Option<JsonValue> {
    let adapter_dir = conversation_adapter_dir().ok()?;
    let home = adapter_dir.parent()?;
    load_continuation_rules_override_from_home(home)
}

pub fn load_continuation_rules_override_from_home(home: &Path) -> Option<JsonValue> {
    let path = home.join(CLEANING_CONTINUATION_OVERRIDE_REL);
    let raw = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "failed to read turn-continuation override rules; using built-in defaults"
            );
            return None;
        }
    };
    match serde_json::from_str::<JsonValue>(&raw) {
        Ok(value) if value.is_object() => Some(value),
        Ok(_) => {
            tracing::warn!(
                path = %path.display(),
                "turn-continuation override rules root must be a JSON object; ignoring"
            );
            None
        }
        Err(err) => {
            tracing::warn!(
                path = %path.display(),
                error = %err,
                "invalid JSON in turn-continuation override rules; ignoring"
            );
            None
        }
    }
}

#[cfg(test)]
#[path = "cleaning_runtime_tests.rs"]
mod tests;
