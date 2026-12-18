use sqlx::SqlitePool;
use std::path::PathBuf;

pub use super::mount_symlinks::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::catalog::{Asset, AssetKind, Source, SourceOrigin};
use crate::backend::domain::mounting::{
    AssetMount, AssetMountUpdateResult, DeploymentStrategy, TargetProfile,
};

pub async fn set_asset_mount_record(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
    enabled: bool,
    strategy: Option<DeploymentStrategy>,
) -> AppResult<AssetMount> {
    if enabled {
        return mount_asset_mount_record(pool, asset_id, profile_id)
            .await
            .map(|result| result.mount);
    }

    let (asset, source, profile) = load_mount_target_sqlx(pool, asset_id, profile_id).await?;
    let default_strategy = validate_mount_target(&source, &profile)?;
    let inspection =
        crate::backend::application::mounting::targeting::inspect_mount(&profile, &asset)?;
    let is_manifest_target = matches!(
        profile.deployment_strategy,
        DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
    );
    if matches!(
        inspection.state,
        crate::backend::domain::PhysicalMountState::Mounted
    ) || (is_manifest_target
        && matches!(
            inspection.state,
            crate::backend::domain::PhysicalMountState::Broken
        ))
    {
        return unmount_asset_mount_record(pool, asset_id, profile_id)
            .await
            .map(|result| result.mount);
    }

    let strategy_to_save = strategy.unwrap_or(default_strategy);
    let result = crate::backend::store::set_asset_mount_sqlx(
        pool,
        asset_id,
        profile_id,
        enabled,
        strategy_to_save,
    )
    .await;
    match &result {
        Ok(_) => {
            tracing::info!(
                action = "skill.mount.preference",
                asset_id = %asset_id,
                profile_id = %profile_id,
                enabled = %enabled,
                "更新 skill 挂载关系成功"
            );
        }
        Err(error) => {
            tracing::error!(
                action = "skill.mount.preference",
                asset_id = %asset_id,
                profile_id = %profile_id,
                enabled = %enabled,
                error = %error,
                "更新 skill 挂载关系失败"
            );
        }
    }
    Ok(result?)
}

pub(super) fn validate_mount_target(
    source: &Source,
    profile: &TargetProfile,
) -> AppResult<DeploymentStrategy> {
    if matches!(
        source.source_origin,
        SourceOrigin::AppTarget | SourceOrigin::AppLocal
    ) {
        return Err(AppError::Validation(
            "app-local skills must be backed up before mounting".to_string(),
        ));
    }

    Ok(profile.deployment_strategy)
}

pub async fn mount_asset_mount_record(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
) -> AppResult<AssetMountUpdateResult> {
    let (asset, source, profile) = load_mount_target_sqlx(pool, asset_id, profile_id).await?;
    mount_preloaded_asset_mount_record(pool, &asset, &source, &profile).await
}

pub async fn mount_preloaded_asset_mount_record(
    pool: &SqlitePool,
    asset: &Asset,
    source: &Source,
    profile: &TargetProfile,
) -> AppResult<AssetMountUpdateResult> {
    let asset_id = asset.id.as_str();
    let profile_id = profile.id.as_str();
    let result = (async {
        let strategy = validate_mount_target(source, profile)?;
        validate_immediate_mount_support(asset, profile)?;

        if matches!(
            strategy,
            DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
        ) {
            return mount_manifest_reference_record(pool, asset, profile, strategy).await;
        }
        if !matches!(strategy, DeploymentStrategy::SymlinkToSource) {
            return Err(AppError::Validation(format!(
                "immediate mount does not support {:?} profiles",
                strategy
            )));
        }

        let inspection =
            crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
        match inspection.state {
            crate::backend::domain::PhysicalMountState::Mounted => {
                let inspection = repair_mounted_symlink_to_real_source(asset, profile, inspection)?;
                let mount = persist_verified_mount(pool, asset, profile, strategy).await?;
                return Ok(AssetMountUpdateResult {
                    mount,
                    status: asset_mount_status(&asset.id, &profile.id, inspection),
                });
            }
            crate::backend::domain::PhysicalMountState::NotMounted => {}
            crate::backend::domain::PhysicalMountState::Conflict
            | crate::backend::domain::PhysicalMountState::Broken => {
                return Err(AppError::Conflict(format!(
                    "target is not available for mounting: {}",
                    inspection.target_path
                )));
            }
        }

        let target_path = PathBuf::from(&inspection.target_path);
        create_mount_symlink(asset, profile, &target_path)?;
        let inspection =
            crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
        if !matches!(
            inspection.state,
            crate::backend::domain::PhysicalMountState::Mounted
        ) {
            remove_created_mount_symlink(&target_path).ok();
            return Err(AppError::Conflict(format!(
                "mount verification failed for {asset_id} on {profile_id}: {}",
                inspection.target_path
            )));
        }

        let mount = match persist_verified_mount(pool, asset, profile, strategy).await {
            Ok(mount) => mount,
            Err(error) => {
                remove_created_mount_symlink(&target_path).ok();
                return Err(error);
            }
        };
        Ok(AssetMountUpdateResult {
            mount,
            status: asset_mount_status(&asset.id, &profile.id, inspection),
        })
    })
    .await;

    match &result {
        Ok(update) => {
            tracing::info!(
                action = "skill.mount.success",
                asset_id = %asset.id,
                skill_name = %asset.name,
                source_id = %asset.source_id,
                profile_id = %profile.id,
                profile_name = %profile.name,
                target_path = %update.status.target_path,
                state = ?update.status.state,
                "skill 挂载成功"
            );
        }
        Err(error) => {
            tracing::error!(
                action = "skill.mount.error",
                asset_id = %asset.id,
                skill_name = %asset.name,
                source_id = %asset.source_id,
                profile_id = %profile.id,
                profile_name = %profile.name,
                error = %error,
                "skill 挂载失败"
            );
        }
    }
    result
}

pub async fn unmount_asset_mount_record(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
) -> AppResult<AssetMountUpdateResult> {
    let (asset, profile) = load_mount_asset_and_profile_sqlx(pool, asset_id, profile_id).await?;
    unmount_preloaded_asset_mount_record(pool, &asset, &profile).await
}

pub async fn unmount_preloaded_asset_mount_record(
    pool: &SqlitePool,
    asset: &Asset,
    profile: &TargetProfile,
) -> AppResult<AssetMountUpdateResult> {
    let asset_id = asset.id.as_str();
    let profile_id = profile.id.as_str();
    let result = (async {
        if matches!(
            profile.deployment_strategy,
            DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
        ) {
            return unmount_manifest_reference_record(pool, asset, profile).await;
        }

        let inspection =
            crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
        let target_path = PathBuf::from(&inspection.target_path);
        let removed_link = matches!(
            inspection.state,
            crate::backend::domain::PhysicalMountState::Mounted
        );

        match inspection.state {
            crate::backend::domain::PhysicalMountState::Mounted => {
                remove_mounted_symlink(&inspection.target_path)?;
                cleanup_empty_workspace_target_dir(profile);
            }
            crate::backend::domain::PhysicalMountState::NotMounted => {}
            crate::backend::domain::PhysicalMountState::Conflict
            | crate::backend::domain::PhysicalMountState::Broken => {
                return Err(AppError::Conflict(format!(
                    "target is not a symlink to this asset: {}",
                    inspection.target_path
                )));
            }
        }

        let inspection =
            crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
        if !matches!(
            inspection.state,
            crate::backend::domain::PhysicalMountState::NotMounted
        ) {
            return Err(AppError::Conflict(format!(
                "unmount verification failed for {asset_id} on {profile_id}: {}",
                inspection.target_path
            )));
        }

        match persist_verified_unmount(pool, asset, profile).await {
            Ok(mount) => Ok(AssetMountUpdateResult {
                mount,
                status: asset_mount_status(&asset.id, &profile.id, inspection),
            }),
            Err(error) => {
                if removed_link {
                    create_mount_symlink(asset, profile, &target_path).ok();
                }
                Err(error)
            }
        }
    })
    .await;

    match &result {
        Ok(update) => {
            tracing::info!(
                action = "skill.unmount.success",
                asset_id = %asset.id,
                skill_name = %asset.name,
                source_id = %asset.source_id,
                profile_id = %profile.id,
                profile_name = %profile.name,
                target_path = %update.status.target_path,
                state = ?update.status.state,
                "skill 卸载成功"
            );
        }
        Err(error) => {
            tracing::error!(
                action = "skill.unmount.error",
                asset_id = %asset.id,
                skill_name = %asset.name,
                source_id = %asset.source_id,
                profile_id = %profile.id,
                profile_name = %profile.name,
                error = %error,
                "skill 卸载失败"
            );
        }
    }
    result
}

pub async fn load_mount_asset_and_profile_sqlx(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
) -> AppResult<(Asset, TargetProfile)> {
    let asset = crate::backend::store::load_asset_sqlx(pool, asset_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("asset not found: {asset_id}")))?;
    let profile =
        crate::backend::application::mounting::profile_ops::load_target_profile_sqlx(
            pool, profile_id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;
    Ok((asset, profile))
}

pub async fn load_batch_mount_inputs_sqlx(
    pool: &SqlitePool,
    profile_id: &str,
) -> AppResult<(Vec<Asset>, Vec<Source>, TargetProfile)> {
    let assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
    let sources = crate::backend::store::load_sources_sqlx(pool).await?;
    let profile =
        crate::backend::application::mounting::profile_ops::load_target_profile_sqlx(
            pool, profile_id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;
    Ok((assets, sources, profile))
}

async fn load_mount_target_sqlx(
    pool: &SqlitePool,
    asset_id: &str,
    profile_id: &str,
) -> AppResult<(Asset, Source, TargetProfile)> {
    let asset = crate::backend::store::load_asset_sqlx(pool, asset_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("asset not found: {asset_id}")))?;
    let source = crate::backend::store::load_source_sqlx(pool, &asset.source_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("source not found: {}", asset.source_id)))?;
    let profile =
        crate::backend::application::mounting::profile_ops::load_target_profile_sqlx(
            pool, profile_id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;
    Ok((asset, source, profile))
}

pub(super) fn validate_immediate_mount_support(asset: &Asset, profile: &TargetProfile) -> AppResult<()> {
    if !profile.enabled {
        return Err(AppError::Validation(format!(
            "profile is disabled: {}",
            profile.name
        )));
    }
    if matches!(asset.kind, AssetKind::Unclassified)
        || !profile.supported_kinds.contains(&asset.kind)
        || !profile.include.kinds.contains(&asset.kind)
    {
        return Err(AppError::Validation(format!(
            "profile {} does not support {:?}",
            profile.name, asset.kind
        )));
    }

    Ok(())
}

async fn persist_verified_mount(
    pool: &SqlitePool,
    asset: &Asset,
    profile: &TargetProfile,
    strategy: DeploymentStrategy,
) -> AppResult<AssetMount> {
    Ok(
        crate::backend::store::persist_verified_mount_sqlx(pool, &asset.id, &profile.id, strategy)
            .await?,
    )
}

async fn persist_verified_unmount(
    pool: &SqlitePool,
    asset: &Asset,
    profile: &TargetProfile,
) -> AppResult<AssetMount> {
    Ok(crate::backend::store::persist_verified_unmount_sqlx(
        pool,
        &asset.id,
        &profile.id,
        profile.deployment_strategy,
    )
    .await?)
}

async fn load_enabled_manifest_assets(
    pool: &SqlitePool,
    profile_id: &str,
    include_asset: Option<&Asset>,
    exclude_asset_id: Option<&str>,
) -> AppResult<(Vec<Asset>, Vec<Source>, Vec<Asset>)> {
    let all_assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
    let all_sources = crate::backend::store::load_sources_sqlx(pool).await?;
    let enabled_mounts =
        crate::backend::store::load_enabled_asset_mounts_sqlx(pool, Some(profile_id)).await?;

    let asset_by_id = all_assets
        .into_iter()
        .map(|item| (item.id.clone(), item))
        .collect::<std::collections::HashMap<_, _>>();
    let mut previous = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for mount in enabled_mounts {
        if let Some(found) = asset_by_id.get(&mount.asset_id) {
            if seen.insert(found.id.clone()) {
                previous.push(found.clone());
            }
        }
    }

    let mut next = previous
        .iter()
        .filter(|item| exclude_asset_id != Some(item.id.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    if let Some(added) = include_asset {
        if !next.iter().any(|item| item.id == added.id) {
            next.push(added.clone());
        }
    }
    Ok((previous, all_sources, next))
}

async fn mount_manifest_reference_record(
    pool: &SqlitePool,
    asset: &Asset,
    profile: &TargetProfile,
    strategy: DeploymentStrategy,
) -> AppResult<AssetMountUpdateResult> {
    let (previous_assets, sources, next_assets) =
        load_enabled_manifest_assets(pool, &profile.id, Some(asset), None).await?;
    let driver = crate::backend::application::mounting::drivers::driver_for_target(profile);
    let reconcile = driver.reconcile_target(profile, &next_assets, &sources, false)?;
    let status_label = if reconcile.skipped_conflicts.is_empty() {
        "ok"
    } else {
        "partial_conflicts"
    };

    let writes = [crate::backend::store::BatchAssetMountWrite {
        asset_id: asset.id.clone(),
        profile_id: profile.id.clone(),
        enabled: true,
        fallback_strategy: strategy,
    }];
    let persisted = match crate::backend::store::set_asset_mounts_batch_sqlx(
        pool,
        &writes,
        &[(profile.id.as_str(), status_label)],
    )
    .await
    {
        Ok(mut mounts) => mounts.pop().ok_or_else(|| {
            AppError::External("manifest mount write returned empty result".to_string())
        })?,
        Err(error) => {
            let _ = driver.reconcile_target(profile, &previous_assets, &sources, false);
            return Err(error.into());
        }
    };
    let inspection = driver.inspect_skill(profile, asset, &[])?;
    Ok(AssetMountUpdateResult {
        mount: persisted,
        status: asset_mount_status(&asset.id, &profile.id, inspection),
    })
}

async fn unmount_manifest_reference_record(
    pool: &SqlitePool,
    asset: &Asset,
    profile: &TargetProfile,
) -> AppResult<AssetMountUpdateResult> {
    let (previous_assets, sources, next_assets) =
        load_enabled_manifest_assets(pool, &profile.id, None, Some(&asset.id)).await?;
    let driver = crate::backend::application::mounting::drivers::driver_for_target(profile);
    let reconcile = driver.reconcile_target(profile, &next_assets, &sources, false)?;
    let status_label = if reconcile.skipped_conflicts.is_empty() {
        "ok"
    } else {
        "partial_conflicts"
    };

    let writes = [crate::backend::store::BatchAssetMountWrite {
        asset_id: asset.id.clone(),
        profile_id: profile.id.clone(),
        enabled: false,
        fallback_strategy: profile.deployment_strategy,
    }];
    let persisted = match crate::backend::store::set_asset_mounts_batch_sqlx(
        pool,
        &writes,
        &[(profile.id.as_str(), status_label)],
    )
    .await
    {
        Ok(mut mounts) => mounts.pop().ok_or_else(|| {
            AppError::External("manifest unmount write returned empty result".to_string())
        })?,
        Err(error) => {
            let _ = driver.reconcile_target(profile, &previous_assets, &sources, false);
            return Err(error.into());
        }
    };
    let inspection = driver.inspect_skill(profile, asset, &[])?;
    Ok(AssetMountUpdateResult {
        mount: persisted,
        status: asset_mount_status(&asset.id, &profile.id, inspection),
    })
}
