//! Repository-to-managed-directory synchronization for developer upgrades (ADR-0030).
//!
//! A developer runs the CLI from a checkout, where the editable adapter sources
//! live under `builtin-assets/adapters/{cleaning,wrappers,drivers}/`. Every trust
//! decision still happens in the managed user directory (#202): the checkout is
//! copied into `$ASSETIWEAVE_HOME/conversation-adapters/` first (`cleaning/` +
//! `wrappers/` + requested driver workspaces), and only then promoted through
//! the same immutable snapshot pipeline as user-state upgrades.
//!
//! Only the requested adapter directories are replaced. Unrelated managed
//! packages stay byte-for-byte untouched, and every copy is staged in a hidden
//! transfer directory before it is swapped into place so a failed sync never
//! leaves a half-written workspace behind.

use asset_core::contracts::{AppError, AppResult};
use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::adapters::runner::CLEANING_RUNTIME_DIR_NAME;

/// Managed-directory children that are host infrastructure, not editable
/// adapter workspaces. They must never be promoted as workspace packages.
pub const RESERVED_MANAGED_DIR_NAMES: &[&str] = &[
    "packages", "staging", "common", "runtime", "cleaning", "wrappers", "drivers",
];

/// Whether a managed-directory child is reserved infrastructure.
///
/// Hidden entries are transient transfer/backup directories created by this
/// module and are excluded for the same reason.
pub fn is_reserved_managed_entry(name: &str) -> bool {
    name.starts_with('.') || RESERVED_MANAGED_DIR_NAMES.contains(&name)
}

/// Copy repository adapter packages plus `cleaning/` and `wrappers/` into the
/// managed user directory.
///
/// Returns the managed destination of every synced package, in input order, so
/// callers promote exactly what they just staged.
pub fn sync_developer_workspaces(
    adapter_root: &Path,
    managed_root: &Path,
    package_dirs: &[PathBuf],
) -> AppResult<Vec<PathBuf>> {
    fs::create_dir_all(managed_root).map_err(AppError::external)?;
    let transfer_root = managed_root.join(format!(".dev-sync-{}", short_uuid()));
    fs::create_dir_all(&transfer_root).map_err(AppError::external)?;

    let result: AppResult<Vec<PathBuf>> = (|| {
        let mut staged = Vec::with_capacity(package_dirs.len());
        let mut unchanged_targets = Vec::new();
        for source in package_dirs {
            let validation =
                crate::adapters::runner::validate_conversation_adapter_package_dir(source)
                    .map_err(AppError::external)?;
            let adapter_id = validation.adapter_validation.manifest.id.clone();
            let target = managed_root.join(&adapter_id);
            let target_matches = target.is_dir()
                && crate::adapters::runner::validate_conversation_adapter_package_dir(&target)
                    .ok()
                    .map(|existing| existing.content_hash)
                    .as_deref()
                    == Some(validation.content_hash.as_str());
            if target_matches {
                unchanged_targets.push((adapter_id, target));
                continue;
            }
            let staged_dir = transfer_root.join(&adapter_id);
            asset_core::host::filesystem::copy_dir(source, &staged_dir)?;
            staged.push((adapter_id, staged_dir));
        }

        // Refresh shared `cleaning/` and `wrappers/` before promoting drivers.
        sync_shared_runtime_layers(adapter_root, managed_root)?;

        let mut synced_by_id = std::collections::BTreeMap::new();
        for (adapter_id, target) in unchanged_targets {
            synced_by_id.insert(adapter_id, target);
        }
        for (adapter_id, staged_dir) in staged {
            let target = managed_root.join(&adapter_id);
            replace_directory(&staged_dir, &target)?;
            synced_by_id.insert(adapter_id, target);
        }
        Ok(synced_by_id.into_values().collect())
    })();

    let _ = fs::remove_dir_all(&transfer_root);
    result
}

fn sync_file_if_changed(source: &Path, destination: &Path) -> AppResult<()> {
    if !source.is_file() {
        return Ok(());
    }
    if let (Ok(src_bytes), Ok(dst_bytes)) = (fs::read(source), fs::read(destination)) {
        if src_bytes == dst_bytes {
            return Ok(());
        }
    }
    let parent = destination.parent().ok_or_else(|| {
        AppError::Validation(format!(
            "destination has no parent directory: {}",
            destination.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(AppError::external)?;
    let temp_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("runtime-file");
    let temporary = parent.join(format!(".{temp_name}.tmp-{}", short_uuid()));
    fs::copy(source, &temporary).map_err(AppError::external)?;
    if destination.is_file() {
        fs::remove_file(destination).map_err(AppError::external)?;
    }
    fs::rename(&temporary, destination).map_err(AppError::external)?;
    Ok(())
}

pub(super) fn sync_tree_if_changed(source_dir: &Path, target_dir: &Path) -> AppResult<()> {
    fs::create_dir_all(target_dir).map_err(AppError::external)?;
    for entry in fs::read_dir(source_dir).map_err(AppError::external)? {
        let entry = entry.map_err(AppError::external)?;
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if matches!(name.as_ref(), ".DS_Store" | "Thumbs.db") {
            continue;
        }
        let src = entry.path();
        let dst = target_dir.join(&file_name);
        let file_type = entry.file_type().map_err(AppError::external)?;
        if file_type.is_dir() {
            sync_tree_if_changed(&src, &dst)?;
        } else if file_type.is_file() {
            sync_file_if_changed(&src, &dst)?;
        }
    }
    Ok(())
}

pub(super) fn sync_shared_runtime_layers(
    adapter_root: &Path,
    managed_root: &Path,
) -> AppResult<()> {
    let source_cleaning = adapter_root.join(CLEANING_RUNTIME_DIR_NAME);
    if !source_cleaning.is_dir() {
        return Err(AppError::Validation(format!(
            "repository cleaning directory was not found: {}",
            source_cleaning.display()
        )));
    }
    sync_tree_if_changed(
        &source_cleaning,
        &managed_root.join(CLEANING_RUNTIME_DIR_NAME),
    )?;

    let source_wrappers = adapter_root.join("wrappers");
    if source_wrappers.is_dir() {
        sync_tree_if_changed(&source_wrappers, &managed_root.join("wrappers"))?;
    }
    Ok(())
}

/// Swap a fully staged directory into its final location.
///
/// The previous revision is parked next to the target first; if the final
/// rename fails the old directory is restored, so the managed root keeps a
/// complete workspace either way.
pub fn replace_directory(staged_dir: &Path, target: &Path) -> AppResult<()> {
    let target_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("adapter");
    let backup = target.with_file_name(format!(".{target_name}.backup-{}", short_uuid()));
    let had_target = target.exists();
    if had_target {
        fs::rename(target, &backup).map_err(AppError::external)?;
    }
    match fs::rename(staged_dir, target) {
        Ok(()) => {
            if had_target {
                let _ = fs::remove_dir_all(&backup);
            }
            Ok(())
        }
        Err(error) => {
            if had_target {
                let _ = fs::rename(&backup, target);
            }
            Err(AppError::external(error))
        }
    }
}
