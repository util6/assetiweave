use crate::mounting::AssetMount;

use super::drivers::{driver_for_target, manifest_driver::AntigravityManifestDriver, MountDriver};
use super::mount_symlinks::remove_mounted_symlink;
use super::profile_ops::{
    load_target_profile_sqlx, load_target_profiles_sqlx, upsert_target_profile_sqlx,
};
use super::targeting::{resolve_link_target, same_path};
use crate::catalog::{Asset, Source};
use crate::mounting::{
    DeploymentStrategy, MigrateTargetToManifestResult, PhysicalMountState, TargetProfile,
    TargetReconcileResult,
};
use crate::scanner::skill_paths::resolve_asset_path;
use crate::service::SkillsService;
use asset_core::contracts::{AppError, AppResult};
use asset_core::host::host_filesystem::HostFilesystem;
use asset_core::host::path_utils::{app_home_dir, expand_path, normalize_std_path_for_storage};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

impl SkillsService {
    pub async fn reconcile_target(
        &self,
        target_id: &str,
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult> {
        let pool = self.kernel.pool();
        let target = load_target_profile_sqlx(pool, target_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("target not found: {target_id}")))?;
        let all_assets = crate::catalog::asset_repo::load_assets_sqlx(pool, None).await?;
        let all_sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
        let enabled_mounts =
            crate::mounting::mount_repo::load_enabled_asset_mounts_sqlx(pool, Some(&target.id))
                .await?;

        let enabled_assets = resolve_enabled_assets(&all_assets, &enabled_mounts);
        let driver = driver_for_target(&target);
        let result = if !target.enabled
            && matches!(
                target.deployment_strategy,
                DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
            ) {
            driver.cleanup_target(&target, dry_run)?
        } else {
            driver.reconcile_target(&target, &enabled_assets, &all_sources, dry_run)?
        };
        if !dry_run {
            let status = if result.skipped_conflicts.is_empty() {
                "ok"
            } else {
                "partial_conflicts"
            };
            crate::mounting::profile_repo::update_target_reconcile_status_sqlx(
                pool, &target.id, status,
            )
            .await?;
        }
        Ok(result)
    }

    pub async fn reconcile_all_targets(
        &self,
        dry_run: bool,
    ) -> AppResult<Vec<TargetReconcileResult>> {
        let pool = self.kernel.pool();
        let targets = load_target_profiles_sqlx(pool).await?;
        let all_assets = crate::catalog::asset_repo::load_assets_sqlx(pool, None).await?;
        let all_sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
        let enabled_mounts =
            crate::mounting::mount_repo::load_enabled_asset_mounts_sqlx(pool, None).await?;

        let mut mount_map: HashMap<String, Vec<_>> = HashMap::new();
        for mount in enabled_mounts {
            mount_map
                .entry(mount.profile_id.clone())
                .or_default()
                .push(mount);
        }

        let mut results = Vec::new();
        for target in targets.into_iter().filter(|item| item.enabled) {
            let target_mounts = mount_map.get(&target.id).map(Vec::as_slice).unwrap_or(&[]);
            let enabled_assets = resolve_enabled_assets(&all_assets, target_mounts);
            let result = driver_for_target(&target).reconcile_target(
                &target,
                &enabled_assets,
                &all_sources,
                dry_run,
            )?;
            if !dry_run {
                let status = if result.skipped_conflicts.is_empty() {
                    "ok"
                } else {
                    "partial_conflicts"
                };
                crate::mounting::profile_repo::update_target_reconcile_status_sqlx(
                    pool, &target.id, status,
                )
                .await?;
            }
            results.push(result);
        }
        Ok(results)
    }

    pub async fn migrate_target_to_manifest(
        &self,
        target_id: &str,
        dry_run: bool,
    ) -> AppResult<MigrateTargetToManifestResult> {
        let pool = self.kernel.pool();
        let existing_target = load_target_profile_sqlx(pool, target_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("target not found: {target_id}")))?;
        let all_assets = crate::catalog::asset_repo::load_assets_sqlx(pool, None).await?;
        let all_sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
        let enabled_mounts =
            crate::mounting::mount_repo::load_enabled_asset_mounts_sqlx(pool, Some(target_id))
                .await?;

        let descriptor = self
            .skills
            .target_catalog()
            .descriptor(&existing_target.target_provider_id)
            .cloned();

        let (next_target, expanded_manifest, expanded_projection) =
            resolve_manifest_migration_target(&existing_target, descriptor.as_ref())?;

        let mut candidate_dirs = Vec::new();
        for raw in &existing_target.target_paths {
            if let Ok(path) = expand_path(raw) {
                candidate_dirs.push(path);
            }
        }
        if let Some(desc) = &descriptor {
            for rule in &desc.default_targets {
                if let Ok(path) = expand_path(&rule.path) {
                    if !candidate_dirs.iter().any(|item| item == &path) {
                        candidate_dirs.push(path);
                    }
                }
            }
            for legacy in &desc.legacy_paths {
                if let Ok(path) = expand_path(legacy) {
                    if !candidate_dirs.iter().any(|item| item == &path) {
                        candidate_dirs.push(path);
                    }
                }
            }
        }

        let scan = scan_legacy_symlinks(&candidate_dirs, &all_assets, &all_sources);

        // Merge already-enabled skills with skills discovered via legacy managed symlinks.
        let mut selected_skill_ids = BTreeSet::new();
        for mount in &enabled_mounts {
            selected_skill_ids.insert(mount.asset_id.clone());
        }
        for skill_id in &scan.discovered_skill_ids {
            selected_skill_ids.insert(skill_id.clone());
        }

        let asset_by_id = all_assets
            .into_iter()
            .map(|asset| (asset.id.clone(), asset))
            .collect::<HashMap<_, _>>();
        let migrated_assets = selected_skill_ids
            .iter()
            .filter_map(|id| asset_by_id.get(id).cloned())
            .collect::<Vec<_>>();

        // 1. Reconcile manifest + projection first (`dry_run` computes diff & detects name conflicts).
        AntigravityManifestDriver.reconcile_target(
            &next_target,
            &migrated_assets,
            &all_sources,
            dry_run,
        )?;

        if !dry_run {
            // 2. Strictly verify every migrated skill inspects as Mounted before removing any legacy symlink.
            for asset in &migrated_assets {
                let inspection =
                    AntigravityManifestDriver.inspect_skill(&next_target, asset, &[])?;
                if !matches!(inspection.state, PhysicalMountState::Mounted) {
                    return Err(AppError::Conflict(format!(
                        "manifest verification failed for {} on {}: {:?} ({:?})",
                        asset.id, target_id, inspection.state, inspection.drift_reason
                    )));
                }
            }

            // 3. Persist upgraded target & discovered mount intents.
            upsert_target_profile_sqlx(pool, &next_target).await?;
            for asset in &migrated_assets {
                if !enabled_mounts.iter().any(|m| m.asset_id == asset.id) {
                    crate::mounting::mount_repo::persist_verified_mount_sqlx(
                        pool,
                        &asset.id,
                        &next_target.id,
                        DeploymentStrategy::ManifestReference,
                    )
                    .await?;
                }
            }
            crate::mounting::profile_repo::update_target_reconcile_status_sqlx(
                pool,
                &next_target.id,
                "ok",
            )
            .await?;

            // 4. Only now remove verified managed legacy symlinks.
            for symlink_path in &scan.managed_symlinks {
                remove_mounted_symlink(&symlink_path.to_string_lossy())?;
            }
        }

        Ok(MigrateTargetToManifestResult {
            target_id: next_target.id,
            dry_run,
            manifest_path: expanded_manifest.to_string_lossy().to_string(),
            projection_path: expanded_projection.to_string_lossy().to_string(),
            migrated_skills: selected_skill_ids.into_iter().collect(),
            removed_symlinks: scan
                .managed_symlinks
                .into_iter()
                .map(|path| path.to_string_lossy().to_string())
                .collect(),
            skipped_entries: scan
                .skipped_entries
                .into_iter()
                .map(|path| path.to_string_lossy().to_string())
                .collect(),
            verified: !dry_run,
        })
    }
}

fn resolve_enabled_assets(all_assets: &[Asset], mounts: &[AssetMount]) -> Vec<Asset> {
    let asset_by_id = all_assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset))
        .collect::<HashMap<_, _>>();
    let mut seen = HashSet::new();
    let mut enabled = Vec::new();
    for mount in mounts {
        if mount.enabled {
            if let Some(asset) = asset_by_id.get(mount.asset_id.as_str()) {
                if seen.insert(asset.id.as_str()) {
                    enabled.push((*asset).clone());
                }
            }
        }
    }
    enabled
}

fn resolve_manifest_migration_target(
    existing: &TargetProfile,
    descriptor: Option<&crate::mounting::TargetProfileDescriptor>,
) -> AppResult<(TargetProfile, PathBuf, PathBuf)> {
    let manifest_anchor = existing
        .manifest_path
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .or_else(|| {
            descriptor
                .and_then(|desc| desc.manifest_path.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        })
        .or_else(|| {
            if existing.target_provider_id == "antigravity" || existing.id == "antigravity" {
                Some("~/.gemini/config/skills.json".to_string())
            } else {
                None
            }
        })
        .ok_or_else(|| {
            AppError::Validation(format!(
                "target {} does not configure manifest_path for migration",
                existing.id
            ))
        })?;
    let expanded_manifest = expand_path(&manifest_anchor)?;
    let stored_manifest = normalize_std_path_for_storage(&expanded_manifest)?;

    let expanded_projection = if let Some(raw) = existing
        .projection_path
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
        .or_else(|| {
            descriptor
                .and_then(|desc| desc.projection_path.as_deref())
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        }) {
        expand_path(&raw)?
    } else if let Ok(home) = app_home_dir() {
        home.join("projections")
            .join(format!("{}.skills.json", existing.id))
    } else {
        expanded_manifest
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(".assetiweave.{}.skills.json", existing.id))
    };
    let stored_projection = normalize_std_path_for_storage(&expanded_projection)?;

    let mut next = existing.clone();
    next.deployment_strategy = DeploymentStrategy::ManifestReference;
    next.manifest_path = Some(stored_manifest);
    next.projection_path = Some(stored_projection);
    if (existing.target_provider_id == "antigravity" || existing.id == "antigravity")
        && existing.target_paths == vec!["~/.antigravity/skills".to_string()]
    {
        next.target_paths = vec!["~/.gemini/config/skills".to_string()];
    }
    Ok((next, expanded_manifest, expanded_projection))
}

struct LegacySymlinkScan {
    discovered_skill_ids: Vec<String>,
    managed_symlinks: Vec<PathBuf>,
    skipped_entries: Vec<PathBuf>,
}

fn scan_legacy_symlinks(
    dirs: &[PathBuf],
    all_assets: &[Asset],
    all_sources: &[Source],
) -> LegacySymlinkScan {
    let managed_skills: Vec<(&str, PathBuf)> = all_assets
        .iter()
        .filter_map(|asset| {
            resolve_asset_path(asset)
                .ok()
                .map(|path| (asset.id.as_str(), path))
        })
        .collect();
    let managed_sources: Vec<PathBuf> = all_sources
        .iter()
        .filter_map(|source| expand_path(&source.root_path).ok())
        .collect();
    let filesystem = HostFilesystem::current();

    let mut discovered_skill_ids = Vec::new();
    let mut seen_skill_ids = HashSet::new();
    let mut managed_symlinks = Vec::new();
    let mut skipped_entries = Vec::new();

    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&entry_path) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                skipped_entries.push(entry_path);
                continue;
            }
            let Ok(linked) = fs::read_link(&entry_path) else {
                skipped_entries.push(entry_path);
                continue;
            };
            let resolved = resolve_link_target(&entry_path, &linked);
            if let Some((skill_id, _)) = managed_skills
                .iter()
                .find(|(_, stored)| same_path(&resolved, stored))
            {
                if seen_skill_ids.insert((*skill_id).to_string()) {
                    discovered_skill_ids.push((*skill_id).to_string());
                }
                managed_symlinks.push(entry_path);
            } else if managed_sources
                .iter()
                .any(|root| filesystem.is_within(&resolved, root))
            {
                managed_symlinks.push(entry_path);
            } else {
                skipped_entries.push(entry_path);
            }
        }
    }

    LegacySymlinkScan {
        discovered_skill_ids,
        managed_symlinks,
        skipped_entries,
    }
}

#[cfg(test)]
#[path = "reconcile_tests.rs"]
mod tests;
