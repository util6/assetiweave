use super::MountDriver;
use crate::backend::application::mounting::mount_symlinks::{
    cleanup_empty_workspace_target_dir, create_mount_symlink, remove_mounted_symlink,
    repair_mounted_symlink_to_real_source,
};
use crate::backend::application::mounting::name_conflicts::ensure_no_asset_name_conflicts;
use crate::backend::application::mounting::targeting::{
    inspect_symlink_mount, resolve_link_target, target_dir as resolve_target_dir, target_path,
    MountInspection,
};
use crate::backend::application::AppResult;
use crate::backend::domain::{
    Asset, PhysicalMountState, Source, TargetProfile, TargetReconcileResult,
};
use crate::backend::infrastructure::host_filesystem::HostFilesystem;
use crate::backend::infrastructure::path_utils::expand_path;
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

pub struct SymlinkMountDriver;

impl MountDriver for SymlinkMountDriver {
    fn inspect_skill(
        &self,
        target: &TargetProfile,
        asset: &Asset,
        _legacy_paths: &[String],
    ) -> AppResult<MountInspection> {
        inspect_symlink_mount(target, asset)
    }

    fn reconcile_target(
        &self,
        target: &TargetProfile,
        enabled_assets: &[Asset],
        sources: &[Source],
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult> {
        ensure_no_asset_name_conflicts(enabled_assets, sources)?;
        let target_root = resolve_target_dir(target)?;

        let mut desired_paths = HashSet::new();
        for asset in enabled_assets {
            if let Ok(path) = target_path(target, asset) {
                desired_paths.insert(path);
            }
        }

        let managed_source_roots: Vec<PathBuf> = sources
            .iter()
            .filter_map(|source| expand_path(&source.root_path).ok())
            .collect();
        let filesystem = HostFilesystem::current();

        let mut removed_count = 0usize;
        let mut applied_count = 0usize;
        let mut skipped_conflicts = Vec::new();
        let mut changed = false;

        if let Ok(entries) = fs::read_dir(&target_root) {
            for entry in entries.flatten() {
                let entry_path = entry.path();
                if desired_paths.contains(&entry_path) {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&entry_path) else {
                    continue;
                };
                if !meta.file_type().is_symlink() {
                    continue;
                }
                let Ok(linked) = fs::read_link(&entry_path) else {
                    continue;
                };
                let resolved = resolve_link_target(&entry_path, &linked);
                let is_managed = managed_source_roots
                    .iter()
                    .any(|root| filesystem.is_within(&resolved, root));
                if is_managed {
                    removed_count += 1;
                    changed = true;
                    if !dry_run {
                        remove_mounted_symlink(&entry_path.to_string_lossy())?;
                    }
                }
            }
        }

        for asset in enabled_assets {
            let inspection = inspect_symlink_mount(target, asset)?;
            match inspection.state {
                PhysicalMountState::Mounted => {
                    if !dry_run {
                        let _ = repair_mounted_symlink_to_real_source(asset, target, inspection);
                    }
                }
                PhysicalMountState::NotMounted => {
                    applied_count += 1;
                    changed = true;
                    if !dry_run {
                        let dst = PathBuf::from(&inspection.target_path);
                        create_mount_symlink(asset, target, &dst)?;
                    }
                }
                PhysicalMountState::Conflict | PhysicalMountState::Broken => {
                    skipped_conflicts.push(inspection.target_path);
                }
            }
        }

        if !dry_run && removed_count > 0 {
            cleanup_empty_workspace_target_dir(target);
        }

        Ok(TargetReconcileResult {
            target_id: target.id.clone(),
            strategy: target.deployment_strategy,
            dry_run,
            manifest_path: None,
            projection_path: None,
            applied_count,
            removed_count,
            skipped_conflicts,
            changed,
        })
    }

    fn cleanup_target(
        &self,
        target: &TargetProfile,
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult> {
        Ok(TargetReconcileResult {
            target_id: target.id.clone(),
            strategy: target.deployment_strategy,
            dry_run,
            manifest_path: None,
            projection_path: None,
            applied_count: 0,
            removed_count: 0,
            skipped_conflicts: Vec::new(),
            changed: false,
        })
    }
}

#[cfg(test)]
#[path = "symlink_driver_tests.rs"]
mod tests;
