use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::{Asset, AssetFormat, PhysicalMountState, TargetProfile};
use crate::backend::infrastructure::path_utils::{expand_path, hash_path};
use std::{
    fs::{self, Metadata},
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct MountInspection {
    pub target_dir: String,
    pub target_path: String,
    pub state: PhysicalMountState,
    pub linked_source: Option<String>,
    pub drift_reason: Option<String>,
}

pub fn target_dir(profile: &TargetProfile) -> AppResult<PathBuf> {
    let target_root = profile
        .target_paths
        .first()
        .ok_or_else(|| AppError::Validation(format!("Profile {} 未配置目标路径", profile.name)))?;
    Ok(expand_path(target_root)?)
}

pub fn target_path(profile: &TargetProfile, asset: &Asset) -> AppResult<PathBuf> {
    Ok(target_dir_for_profile_asset(profile, asset)?.join(target_link_name(asset)))
}

pub fn inspect_mount(profile: &TargetProfile, asset: &Asset) -> AppResult<MountInspection> {
    super::drivers::driver_for_target(profile).inspect_skill(profile, asset, &[])
}

pub fn inspect_mount_with_catalog(
    profile: &TargetProfile,
    asset: &Asset,
    catalog: &crate::backend::application::mounting::target_catalog::TargetCatalog,
) -> AppResult<MountInspection> {
    if matches!(
        profile.deployment_strategy,
        crate::backend::domain::DeploymentStrategy::ManifestReference
            | crate::backend::domain::DeploymentStrategy::ConfigMerge
    ) {
        let legacy_paths = catalog
            .descriptor(&profile.target_provider_id)
            .map(|descriptor| descriptor.legacy_paths.as_slice())
            .unwrap_or(&[]);
        return super::drivers::driver_for_target(profile).inspect_skill(
            profile,
            asset,
            legacy_paths,
        );
    }
    let target_dir_path = target_dir_for_asset(profile, asset, catalog)?;
    inspect_symlink_mount_at_dir(target_dir_path, asset)
}

pub(crate) fn inspect_symlink_mount(
    profile: &TargetProfile,
    asset: &Asset,
) -> AppResult<MountInspection> {
    let target_dir_path = target_dir_for_profile_asset(profile, asset)?;
    inspect_symlink_mount_at_dir(target_dir_path, asset)
}

fn inspect_symlink_mount_at_dir(
    target_dir_path: PathBuf,
    asset: &Asset,
) -> AppResult<MountInspection> {
    let target_path = target_dir_path.join(target_link_name(asset));
    let target_dir_label = target_dir_path.to_string_lossy().to_string();

    let raw_source = crate::backend::infrastructure::scanner::skill_paths::resolve_asset_path(asset)?;
    if !raw_source.exists() {
        let linked_source = fs::symlink_metadata(&target_path).ok().and_then(|meta| {
            if meta.file_type().is_symlink() {
                fs::read_link(&target_path)
                    .ok()
                    .map(|linked| resolve_link_target(&target_path, &linked).to_string_lossy().to_string())
            } else {
                None
            }
        });
        return Ok(MountInspection {
            target_dir: target_dir_label,
            target_path: target_path.to_string_lossy().to_string(),
            state: PhysicalMountState::Broken,
            linked_source,
            drift_reason: Some("source_path_missing".to_string()),
        });
    }

    let source_path = canonical_source_path(asset)?;
    let metadata = match fs::symlink_metadata(&target_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(MountInspection {
                target_dir: target_dir_label,
                target_path: target_path.to_string_lossy().to_string(),
                state: PhysicalMountState::NotMounted,
                linked_source: None,
                drift_reason: None,
            });
        }
        Err(error) => return Err(AppError::External(error.to_string())),
    };

    if !metadata.file_type().is_symlink() {
        let (state, drift_reason) = if same_path(&target_path, &source_path)
            || target_content_matches_asset_source(asset, &source_path, &target_path, &metadata)
                .unwrap_or(false)
        {
            (PhysicalMountState::NotMounted, None)
        } else {
            (
                PhysicalMountState::Conflict,
                Some("conflict_occupied".to_string()),
            )
        };
        return Ok(MountInspection {
            target_dir: target_dir_label,
            target_path: target_path.to_string_lossy().to_string(),
            state,
            linked_source: None,
            drift_reason,
        });
    }

    let linked_path =
        fs::read_link(&target_path).map_err(|error| AppError::External(error.to_string()))?;
    let resolved_link = resolve_link_target(&target_path, &linked_path);
    let (state, drift_reason) = if same_path(&resolved_link, &source_path) {
        (PhysicalMountState::Mounted, None)
    } else if !resolved_link.exists() {
        (
            PhysicalMountState::Broken,
            Some("broken_symlink".to_string()),
        )
    } else {
        (
            PhysicalMountState::Conflict,
            Some("conflict_occupied".to_string()),
        )
    };

    Ok(MountInspection {
        target_dir: target_dir_label,
        target_path: target_path.to_string_lossy().to_string(),
        state,
        linked_source: Some(resolved_link.to_string_lossy().to_string()),
        drift_reason,
    })
}

fn target_dir_for_asset(
    profile: &TargetProfile,
    asset: &Asset,
    catalog: &crate::backend::application::mounting::target_catalog::TargetCatalog,
) -> AppResult<PathBuf> {
    let descriptor = catalog.require_descriptor(&profile.target_provider_id)?;
    let target_index = descriptor
        .default_targets
        .iter()
        .position(|target| target.asset_kind == asset.kind);
    let target_root = target_index
        .and_then(|index| profile.target_paths.get(index))
        .or_else(|| profile.target_paths.first())
        .ok_or_else(|| AppError::Validation(format!("Profile {} 未配置目标路径", profile.name)))?;
    Ok(expand_path(target_root)?)
}

pub(crate) fn target_dir_for_profile_asset(
    profile: &TargetProfile,
    asset: &Asset,
) -> AppResult<PathBuf> {
    let target_index = profile
        .supported_kinds
        .iter()
        .position(|kind| *kind == asset.kind);
    let target_root = target_index
        .and_then(|index| profile.target_paths.get(index))
        .or_else(|| profile.target_paths.first())
        .ok_or_else(|| AppError::Validation(format!("Profile {} 未配置目标路径", profile.name)))?;
    Ok(expand_path(target_root)?)
}

pub(crate) fn target_link_name(asset: &Asset) -> String {
    let base_name = asset.effective_slug();
    if matches!(asset.format, AssetFormat::Directory) {
        return base_name.to_string();
    }

    Path::new(&asset.relative_path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| format!("{base_name}.{extension}"))
        .unwrap_or_else(|| base_name.to_string())
}

pub(crate) fn resolve_link_target(link_path: &Path, linked_path: &Path) -> PathBuf {
    if linked_path.is_absolute() {
        return linked_path.to_path_buf();
    }

    link_path
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .join(linked_path)
}

pub(crate) fn same_path(left: &Path, right: &Path) -> bool {
    crate::backend::infrastructure::host_filesystem::HostFilesystem::current()
        .same_path(left, right)
}

pub fn canonical_source_path(asset: &Asset) -> AppResult<PathBuf> {
    crate::backend::infrastructure::scanner::skill_paths::resolve_asset_path(asset)?
        .canonicalize()
        .map_err(|error| AppError::External(error.to_string()))
}

pub fn target_is_asset_source(asset: &Asset, target_path: &Path) -> AppResult<bool> {
    let source_path = canonical_source_path(asset)?;
    Ok(same_path(target_path, &source_path))
}

pub fn target_content_matches_asset(asset: &Asset, target_path: &Path) -> AppResult<bool> {
    let source_path = canonical_source_path(asset)?;
    let metadata =
        fs::symlink_metadata(target_path).map_err(|error| AppError::External(error.to_string()))?;
    target_content_matches_asset_source(asset, &source_path, target_path, &metadata)
}

fn target_content_matches_asset_source(
    asset: &Asset,
    source_path: &Path,
    target_path: &Path,
    target_metadata: &Metadata,
) -> AppResult<bool> {
    if target_metadata.file_type().is_symlink() {
        return Ok(false);
    }
    if source_path.is_dir() != target_metadata.is_dir() {
        return Ok(false);
    }

    let target_hash = hash_path(target_path)?;
    if let Some(content_hash) = asset.content_hash.as_ref().filter(|hash| !hash.is_empty()) {
        return Ok(content_hash == &target_hash);
    }

    Ok(hash_path(source_path)? == target_hash)
}

#[cfg(test)]
#[path = "targeting_tests.rs"]
mod tests;
