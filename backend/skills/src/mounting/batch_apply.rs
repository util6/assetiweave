use super::drivers::driver_for_target;
use super::mount_ops::{validate_immediate_mount_support, validate_mount_target};
use super::mount_symlinks::{
    asset_mount_status, cleanup_empty_workspace_target_dir, create_mount_symlink,
    remove_created_mount_symlink, remove_mounted_symlink, repair_mounted_symlink_to_real_source,
};
use super::targeting::inspect_mount;
use crate::catalog::{Asset, Source};
use crate::mounting::mount_repo::BatchAssetMountWrite;
use crate::mounting::{
    AssetMount, AssetMountUpdateResult, DeploymentStrategy, PhysicalMountState, TargetProfile,
};
use asset_core::contracts::{AppError, AppResult};
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub struct ProfileBatchPlan<'a> {
    pub profile: &'a TargetProfile,
    pub unmount_assets: Vec<&'a Asset>,
    pub mount_assets: Vec<(&'a Asset, &'a Source)>,
}

pub struct BatchItemError {
    pub asset_id: String,
    pub asset_name: Option<String>,
    pub message: String,
}

pub struct AppliedProfileBatch {
    pub profile_id: String,
    pub updates: Vec<AssetMountUpdateResult>,
    pub errors: Vec<BatchItemError>,
}

enum RollbackOp<'a> {
    RemoveCreatedSymlink {
        target_path: PathBuf,
    },
    RestoreRemovedSymlink {
        asset: &'a Asset,
        profile: &'a TargetProfile,
        target_path: PathBuf,
    },
    RestoreManifest {
        profile: &'a TargetProfile,
        previous_assets: Vec<Asset>,
    },
}

struct PendingProfileOp<'a> {
    asset: &'a Asset,
    enabled: bool,
    strategy: DeploymentStrategy,
}

pub async fn execute_multi_profile_batch<'a, OnItem>(
    pool: &SqlitePool,
    plans: &[ProfileBatchPlan<'a>],
    all_assets: &[Asset],
    all_sources: &[Source],
    mut on_item: OnItem,
) -> AppResult<Vec<AppliedProfileBatch>>
where
    OnItem: FnMut(usize, usize, &str) -> AppResult<()>,
{
    let total_items: usize = plans
        .iter()
        .map(|plan| plan.unmount_assets.len() + plan.mount_assets.len())
        .sum();
    let asset_by_id: HashMap<&str, &Asset> = all_assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset))
        .collect();

    let mut progress_index = 0usize;
    let mut all_writes: Vec<BatchAssetMountWrite> = Vec::new();
    let mut reconciled_targets: Vec<(String, &'static str)> = Vec::new();
    let mut rollbacks: Vec<RollbackOp<'a>> = Vec::new();
    let mut pending_by_profile: Vec<Vec<PendingProfileOp<'a>>> = Vec::with_capacity(plans.len());
    let mut errors_by_profile: Vec<Vec<BatchItemError>> = Vec::with_capacity(plans.len());

    for plan in plans {
        let profile = plan.profile;
        let mut profile_pending: Vec<PendingProfileOp<'a>> = Vec::new();
        let mut profile_errors: Vec<BatchItemError> = Vec::new();

        let step_result = if matches!(
            profile.deployment_strategy,
            DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
        ) {
            execute_manifest_profile_plan(
                pool,
                plan,
                &asset_by_id,
                all_sources,
                &mut progress_index,
                total_items,
                &mut on_item,
                &mut profile_pending,
                &mut profile_errors,
                &mut reconciled_targets,
                &mut rollbacks,
            )
            .await
        } else {
            execute_symlink_profile_plan(
                plan,
                &mut progress_index,
                total_items,
                &mut on_item,
                &mut profile_pending,
                &mut profile_errors,
                &mut rollbacks,
            )
        };
        if let Err(error) = step_result {
            rollback_filesystem_ops(rollbacks, all_sources);
            return Err(error);
        }

        for pending in &profile_pending {
            all_writes.push(BatchAssetMountWrite {
                asset_id: pending.asset.id.clone(),
                profile_id: profile.id.clone(),
                enabled: pending.enabled,
                fallback_strategy: pending.strategy,
            });
        }
        pending_by_profile.push(profile_pending);
        errors_by_profile.push(profile_errors);
    }

    let reconciled_refs: Vec<(&str, &str)> = reconciled_targets
        .iter()
        .map(|(id, status)| (id.as_str(), *status))
        .collect();

    let persisted_mounts = match crate::mounting::mount_repo::set_asset_mounts_batch_sqlx(
        pool,
        &all_writes,
        &reconciled_refs,
    )
    .await
    {
        Ok(mounts) => mounts,
        Err(error) => {
            rollback_filesystem_ops(rollbacks, all_sources);
            return Err(error.into());
        }
    };

    let mut mount_by_key: HashMap<(String, String), AssetMount> =
        HashMap::with_capacity(persisted_mounts.len());
    for mount in persisted_mounts {
        mount_by_key.insert((mount.profile_id.clone(), mount.asset_id.clone()), mount);
    }

    let mut outcomes = Vec::with_capacity(plans.len());
    for ((plan, pending), errors) in plans.iter().zip(pending_by_profile).zip(errors_by_profile) {
        let driver = driver_for_target(plan.profile);
        let mut updates = Vec::with_capacity(pending.len());
        for item in pending {
            let mount = mount_by_key
                .remove(&(plan.profile.id.clone(), item.asset.id.clone()))
                .ok_or_else(|| {
                    AppError::Storage(format!(
                        "persisted batch mount missing for {} on {}",
                        item.asset.id, plan.profile.id
                    ))
                })?;
            let inspection = driver.inspect_skill(plan.profile, item.asset, &[])?;
            updates.push(AssetMountUpdateResult {
                mount,
                status: asset_mount_status(&item.asset.id, &plan.profile.id, inspection),
            });
        }
        outcomes.push(AppliedProfileBatch {
            profile_id: plan.profile.id.clone(),
            updates,
            errors,
        });
    }

    Ok(outcomes)
}

#[allow(clippy::too_many_arguments)]
async fn execute_manifest_profile_plan<'a, OnItem>(
    pool: &SqlitePool,
    plan: &ProfileBatchPlan<'a>,
    asset_by_id: &HashMap<&str, &Asset>,
    all_sources: &[Source],
    progress_index: &mut usize,
    total_items: usize,
    on_item: &mut OnItem,
    profile_pending: &mut Vec<PendingProfileOp<'a>>,
    profile_errors: &mut Vec<BatchItemError>,
    reconciled_targets: &mut Vec<(String, &'static str)>,
    rollbacks: &mut Vec<RollbackOp<'a>>,
) -> AppResult<()>
where
    OnItem: FnMut(usize, usize, &str) -> AppResult<()>,
{
    let profile = plan.profile;
    let enabled_mounts =
        crate::mounting::mount_repo::load_enabled_asset_mounts_sqlx(pool, Some(&profile.id))
            .await?;
    let mut previous_assets = Vec::new();
    let mut seen_prev = HashSet::new();
    for mount in enabled_mounts {
        if let Some(found) = asset_by_id.get(mount.asset_id.as_str()) {
            if seen_prev.insert(found.id.clone()) {
                previous_assets.push((*found).clone());
            }
        }
    }

    let mut unmount_ids = HashSet::new();
    let mut staged_pending: Vec<PendingProfileOp<'a>> = Vec::new();
    for asset in &plan.unmount_assets {
        on_item(*progress_index, total_items, &asset.id)?;
        *progress_index += 1;
        unmount_ids.insert(asset.id.clone());
        staged_pending.push(PendingProfileOp {
            asset,
            enabled: false,
            strategy: profile.deployment_strategy,
        });
    }

    let mut valid_mounts: Vec<&'a Asset> = Vec::new();
    for &(asset, source) in &plan.mount_assets {
        on_item(*progress_index, total_items, &asset.id)?;
        *progress_index += 1;
        match validate_mount_target(source, profile)
            .and_then(|_| validate_immediate_mount_support(asset, profile))
        {
            Ok(()) => {
                valid_mounts.push(asset);
                staged_pending.push(PendingProfileOp {
                    asset,
                    enabled: true,
                    strategy: profile.deployment_strategy,
                });
            }
            Err(error) => {
                profile_errors.push(BatchItemError {
                    asset_id: asset.id.clone(),
                    asset_name: Some(asset.name.clone()),
                    message: error.to_string(),
                });
            }
        }
    }

    if staged_pending.is_empty() {
        return Ok(());
    }

    let mut next_assets: Vec<Asset> = previous_assets
        .iter()
        .filter(|item| !unmount_ids.contains(&item.id))
        .cloned()
        .collect();
    for asset in valid_mounts {
        if !next_assets.iter().any(|existing| existing.id == asset.id) {
            next_assets.push(asset.clone());
        }
    }

    let driver = driver_for_target(profile);
    match driver.reconcile_target(profile, &next_assets, all_sources, false) {
        Ok(reconcile_result) => {
            let status = if reconcile_result.skipped_conflicts.is_empty() {
                "ok"
            } else {
                "partial_conflicts"
            };
            reconciled_targets.push((profile.id.clone(), status));
            rollbacks.push(RollbackOp::RestoreManifest {
                profile,
                previous_assets,
            });
            profile_pending.extend(staged_pending);
        }
        Err(error) => {
            let message = error.to_string();
            for item in staged_pending {
                profile_errors.push(BatchItemError {
                    asset_id: item.asset.id.clone(),
                    asset_name: Some(item.asset.name.clone()),
                    message: message.clone(),
                });
            }
        }
    }

    Ok(())
}

fn execute_symlink_profile_plan<'a, OnItem>(
    plan: &ProfileBatchPlan<'a>,
    progress_index: &mut usize,
    total_items: usize,
    on_item: &mut OnItem,
    profile_pending: &mut Vec<PendingProfileOp<'a>>,
    profile_errors: &mut Vec<BatchItemError>,
    rollbacks: &mut Vec<RollbackOp<'a>>,
) -> AppResult<()>
where
    OnItem: FnMut(usize, usize, &str) -> AppResult<()>,
{
    let profile = plan.profile;
    let mut removed_any = false;
    for asset in &plan.unmount_assets {
        on_item(*progress_index, total_items, &asset.id)?;
        *progress_index += 1;
        match apply_single_symlink_unmount(profile, asset) {
            Ok(Some(removed_path)) => {
                removed_any = true;
                rollbacks.push(RollbackOp::RestoreRemovedSymlink {
                    asset,
                    profile,
                    target_path: removed_path,
                });
                profile_pending.push(PendingProfileOp {
                    asset,
                    enabled: false,
                    strategy: profile.deployment_strategy,
                });
            }
            Ok(None) => {
                profile_pending.push(PendingProfileOp {
                    asset,
                    enabled: false,
                    strategy: profile.deployment_strategy,
                });
            }
            Err(error) => {
                profile_errors.push(BatchItemError {
                    asset_id: asset.id.clone(),
                    asset_name: Some(asset.name.clone()),
                    message: error.to_string(),
                });
            }
        }
    }

    if removed_any {
        cleanup_empty_workspace_target_dir(profile);
    }

    for &(asset, source) in &plan.mount_assets {
        on_item(*progress_index, total_items, &asset.id)?;
        *progress_index += 1;
        match apply_single_symlink_mount(profile, asset, source) {
            Ok(created_path) => {
                if let Some(target_path) = created_path {
                    rollbacks.push(RollbackOp::RemoveCreatedSymlink { target_path });
                }
                profile_pending.push(PendingProfileOp {
                    asset,
                    enabled: true,
                    strategy: profile.deployment_strategy,
                });
            }
            Err(error) => {
                profile_errors.push(BatchItemError {
                    asset_id: asset.id.clone(),
                    asset_name: Some(asset.name.clone()),
                    message: error.to_string(),
                });
            }
        }
    }

    Ok(())
}

fn apply_single_symlink_unmount(
    profile: &TargetProfile,
    asset: &Asset,
) -> AppResult<Option<PathBuf>> {
    let inspection = inspect_mount(profile, asset)?;
    let target_path = PathBuf::from(&inspection.target_path);
    let removed_link = match inspection.state {
        PhysicalMountState::Mounted => {
            remove_mounted_symlink(&inspection.target_path)?;
            true
        }
        PhysicalMountState::NotMounted => false,
        PhysicalMountState::Conflict | PhysicalMountState::Broken => {
            return Err(AppError::Conflict(format!(
                "target is not a symlink to this asset: {}",
                inspection.target_path
            )));
        }
    };

    let after = inspect_mount(profile, asset)?;
    if !matches!(after.state, PhysicalMountState::NotMounted) {
        if removed_link {
            let _ = create_mount_symlink(asset, profile, &target_path);
        }
        return Err(AppError::Conflict(format!(
            "unmount verification failed for {} on {}: {}",
            asset.id, profile.id, after.target_path
        )));
    }
    Ok(removed_link.then_some(target_path))
}

fn apply_single_symlink_mount(
    profile: &TargetProfile,
    asset: &Asset,
    source: &Source,
) -> AppResult<Option<PathBuf>> {
    let strategy = validate_mount_target(source, profile)?;
    validate_immediate_mount_support(asset, profile)?;
    if !matches!(strategy, DeploymentStrategy::SymlinkToSource) {
        return Err(AppError::Validation(format!(
            "immediate mount does not support {:?} profiles",
            strategy
        )));
    }

    let inspection = inspect_mount(profile, asset)?;
    match inspection.state {
        PhysicalMountState::Mounted => {
            repair_mounted_symlink_to_real_source(asset, profile, inspection)?;
            return Ok(None);
        }
        PhysicalMountState::NotMounted => {}
        PhysicalMountState::Conflict | PhysicalMountState::Broken => {
            return Err(AppError::Conflict(format!(
                "target is not available for mounting: {}",
                inspection.target_path
            )));
        }
    }

    let target_path = PathBuf::from(&inspection.target_path);
    create_mount_symlink(asset, profile, &target_path)?;
    let verified = inspect_mount(profile, asset)?;
    if !matches!(verified.state, PhysicalMountState::Mounted) {
        let _ = remove_created_mount_symlink(&target_path);
        return Err(AppError::Conflict(format!(
            "mount verification failed for {} on {}: {}",
            asset.id, profile.id, verified.target_path
        )));
    }
    Ok(Some(target_path))
}

fn rollback_filesystem_ops<'a>(rollbacks: Vec<RollbackOp<'a>>, all_sources: &[Source]) {
    for op in rollbacks.into_iter().rev() {
        match op {
            RollbackOp::RemoveCreatedSymlink { target_path } => {
                let _ = remove_created_mount_symlink(&target_path);
            }
            RollbackOp::RestoreRemovedSymlink {
                asset,
                profile,
                target_path,
            } => {
                let _ = create_mount_symlink(asset, profile, &target_path);
            }
            RollbackOp::RestoreManifest {
                profile,
                previous_assets,
            } => {
                let _ = driver_for_target(profile).reconcile_target(
                    profile,
                    &previous_assets,
                    all_sources,
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "batch_apply_tests.rs"]
mod tests;
