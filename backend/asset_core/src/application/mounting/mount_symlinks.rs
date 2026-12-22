use crate::backend::application::catalog::catalog_ops::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::catalog::Asset;
use crate::backend::domain::mounting::{AssetMountStatus, PhysicalMountStateDto, TargetProfile};
use crate::backend::infrastructure::host_filesystem::{HostFilesystem, SymlinkKind};
use crate::backend::infrastructure::path_utils::display_path_or_original;
use sqlx::SqlitePool;
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Minimal symlink operations needed by mount deploy / repair / cleanup.
///
/// Production delegates to [`HostFilesystem`]; unit tests inject failures such
/// as Windows unprivileged symlink creation (os error 1314) without needing an
/// elevated host or real symlink privileges.
pub(crate) trait MountLinkFs {
    fn read_link(&self, path: &Path) -> AppResult<PathBuf>;
    fn symlink_kind(&self, path: &Path) -> AppResult<SymlinkKind>;
    /// Reports whether `path` is a symlink without following it; missing paths report `false`.
    fn is_symlink(&self, path: &Path) -> AppResult<bool>;
    fn remove_symlink(&self, path: &Path) -> AppResult<()>;
    fn create_symlink(&self, source: &Path, target: &Path) -> AppResult<()>;
    fn create_symlink_with_kind(
        &self,
        source: &Path,
        target: &Path,
        kind: SymlinkKind,
    ) -> AppResult<()>;
}

pub(crate) struct HostMountLinkFs {
    filesystem: HostFilesystem,
}

impl HostMountLinkFs {
    fn current() -> Self {
        Self {
            filesystem: HostFilesystem::current(),
        }
    }
}

impl MountLinkFs for HostMountLinkFs {
    fn read_link(&self, path: &Path) -> AppResult<PathBuf> {
        self.filesystem.read_link(path).map_err(AppError::from)
    }

    fn symlink_kind(&self, path: &Path) -> AppResult<SymlinkKind> {
        self.filesystem.symlink_kind(path).map_err(AppError::from)
    }

    fn is_symlink(&self, path: &Path) -> AppResult<bool> {
        self.filesystem.is_symlink(path).map_err(AppError::from)
    }

    fn remove_symlink(&self, path: &Path) -> AppResult<()> {
        self.filesystem.remove_symlink(path).map_err(AppError::from)
    }

    fn create_symlink(&self, source: &Path, target: &Path) -> AppResult<()> {
        self.filesystem
            .create_symlink(source, target)
            .map_err(AppError::from)
    }

    fn create_symlink_with_kind(
        &self,
        source: &Path,
        target: &Path,
        kind: SymlinkKind,
    ) -> AppResult<()> {
        self.filesystem
            .create_symlink_with_kind(source, target, kind)
            .map_err(AppError::from)
    }
}

pub fn create_mount_symlink(
    asset: &Asset,
    profile: &TargetProfile,
    target_path: &Path,
) -> AppResult<()> {
    create_mount_symlink_with_fs(&HostMountLinkFs::current(), asset, profile, target_path)
}

pub(crate) fn create_mount_symlink_with_fs(
    filesystem: &dyn MountLinkFs,
    asset: &Asset,
    profile: &TargetProfile,
    target_path: &Path,
) -> AppResult<()> {
    ensure_target_within_profile(profile, target_path)?;
    let source_path =
        crate::backend::application::mounting::targeting::canonical_source_path(asset)?;
    prepare_target_for_mount_symlink(asset, target_path)?;

    let parent = target_path
        .parent()
        .ok_or_else(|| {
            format!(
                "target path is missing parent directory: {}",
                target_path.display()
            )
        })
        .map_err(AppError::external)?;
    fs::create_dir_all(parent).map_err(AppError::external)?;
    filesystem.create_symlink(&source_path, target_path)
}

pub fn prepare_target_for_mount_symlink(asset: &Asset, target_path: &Path) -> AppResult<()> {
    let metadata = match fs::symlink_metadata(target_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(AppError::External(error.to_string())),
    };
    if metadata.file_type().is_symlink() {
        return Err(AppError::Conflict(format!(
            "target symlink already exists: {}",
            target_path.display()
        )));
    }
    if crate::backend::application::mounting::targeting::target_is_asset_source(asset, target_path)?
    {
        return Err(AppError::Conflict(format!(
            "target path is the asset source path: {}",
            target_path.display()
        )));
    }
    if !crate::backend::application::mounting::targeting::target_content_matches_asset(
        asset,
        target_path,
    )? {
        return Err(AppError::Conflict(format!(
            "target exists with different content: {}",
            target_path.display()
        )));
    }

    crate::backend::infrastructure::runtime::config::ensure_test_filesystem_mutation_isolated(
        target_path,
        "prepare_mount_target",
    )?;
    if metadata.is_dir() {
        Ok(fs::remove_dir_all(target_path).map_err(AppError::external)?)
    } else if metadata.is_file() {
        Ok(fs::remove_file(target_path).map_err(AppError::external)?)
    } else {
        Err(AppError::Conflict(format!(
            "unsupported target type for replacement: {}",
            target_path.display()
        )))
    }
}

pub async fn repair_ghost_mount_symlinks_sqlx(
    pool: &SqlitePool,
    asset_id: Option<&str>,
) -> AppResult<()> {
    let (assets, profiles) = load_mount_status_inputs_sqlx(pool).await?;
    repair_ghost_mount_symlinks_for_assets(&assets, &profiles, asset_id)
}

pub fn repair_ghost_mount_symlinks_for_assets(
    assets: &[Asset],
    profiles: &[TargetProfile],
    asset_id: Option<&str>,
) -> AppResult<()> {
    for asset in assets
        .iter()
        .filter(|asset| asset_id.map(|id| asset.id == id).unwrap_or(true))
    {
        for profile in profiles.iter().filter(|profile| {
            profile.enabled
                && !matches!(
                    profile.deployment_strategy,
                    crate::backend::domain::DeploymentStrategy::ManifestReference
                        | crate::backend::domain::DeploymentStrategy::ConfigMerge
                )
        }) {
            let inspection =
                crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
            repair_mounted_symlink_to_real_source(asset, profile, inspection)?;
        }
    }
    Ok(())
}

pub fn repair_mounted_symlink_to_real_source(
    asset: &Asset,
    profile: &TargetProfile,
    inspection: crate::backend::application::mounting::targeting::MountInspection,
) -> AppResult<crate::backend::application::mounting::targeting::MountInspection> {
    if !matches!(
        inspection.state,
        crate::backend::domain::PhysicalMountState::Mounted
    ) {
        return Ok(inspection);
    }

    let target_path = PathBuf::from(&inspection.target_path);
    let expected_source_path =
        crate::backend::application::mounting::targeting::canonical_source_path(asset)?;
    let linked_source = inspection
        .linked_source
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_default();
    if linked_source == expected_source_path {
        return Ok(inspection);
    }

    let metadata = fs::symlink_metadata(&target_path).map_err(AppError::external)?;
    if !metadata.file_type().is_symlink() {
        return Ok(inspection);
    }

    let filesystem = HostMountLinkFs::current();
    let previous_link = filesystem.read_link(&target_path)?;
    let previous_kind = filesystem.symlink_kind(&target_path)?;
    replace_mounted_symlink_with(
        &filesystem,
        &target_path,
        &expected_source_path,
        &previous_link,
        previous_kind,
        || {
            let repaired =
                crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
            Ok(matches!(
                repaired.state,
                crate::backend::domain::PhysicalMountState::Mounted
            ))
        },
    )?;

    crate::backend::application::mounting::targeting::inspect_mount(profile, asset)
}

/// Replaces a mounted symlink with rollback on creation or verification failure.
///
/// If creating the expected link fails (for example Windows returns os error
/// 1314 without Developer Mode / elevation), the previous link is restored so
/// the mount target is never left in a broken state. A link that is created
/// but fails verification is removed before restoring the previous link.
pub(crate) fn replace_mounted_symlink_with<Verify>(
    filesystem: &dyn MountLinkFs,
    target_path: &Path,
    expected_source_path: &Path,
    previous_link: &Path,
    previous_kind: SymlinkKind,
    verify: Verify,
) -> AppResult<()>
where
    Verify: FnOnce() -> AppResult<bool>,
{
    filesystem.remove_symlink(target_path)?;
    if let Err(error) = filesystem.create_symlink(expected_source_path, target_path) {
        restore_previous_link(filesystem, target_path, previous_link, previous_kind);
        return Err(error);
    }

    let verified = match verify() {
        Ok(verified) => verified,
        Err(error) => {
            filesystem.remove_symlink(target_path).ok();
            restore_previous_link(filesystem, target_path, previous_link, previous_kind);
            return Err(error);
        }
    };
    if !verified {
        filesystem.remove_symlink(target_path).ok();
        restore_previous_link(filesystem, target_path, previous_link, previous_kind);
        return Err(AppError::Conflict(format!(
            "ghost symlink repair verification failed: {}",
            target_path.display()
        )));
    }
    Ok(())
}

fn restore_previous_link(
    filesystem: &dyn MountLinkFs,
    target_path: &Path,
    previous_link: &Path,
    previous_kind: SymlinkKind,
) {
    filesystem
        .create_symlink_with_kind(previous_link, target_path, previous_kind)
        .ok();
}

pub fn ensure_target_within_profile(profile: &TargetProfile, target_path: &Path) -> AppResult<()> {
    let target_dir = crate::backend::application::mounting::targeting::target_dir(profile)?;
    if !crate::backend::infrastructure::host_filesystem::HostFilesystem::current()
        .is_within(target_path, &target_dir)
    {
        return Err(AppError::Conflict(format!(
            "refusing to write outside profile target directory: {}",
            target_path.display()
        )));
    }
    Ok(())
}

pub fn remove_created_mount_symlink(target_path: &Path) -> AppResult<()> {
    remove_created_mount_symlink_with_fs(&HostMountLinkFs::current(), target_path)
}

pub(crate) fn remove_created_mount_symlink_with_fs(
    filesystem: &dyn MountLinkFs,
    target_path: &Path,
) -> AppResult<()> {
    if !filesystem.is_symlink(target_path)? {
        return Ok(());
    }
    filesystem.remove_symlink(target_path)
}

pub fn remove_mounted_symlink(target_path: &str) -> AppResult<()> {
    remove_mounted_symlink_with_fs(&HostMountLinkFs::current(), Path::new(target_path))
}

/// Remove empty target directory (and empty parent `.agents` dir if applicable)
/// strictly inside `workspace_root` when cleaning up a workspace-scoped target.
pub fn cleanup_empty_workspace_target_dir(profile: &TargetProfile) {
    if profile.scope != crate::backend::domain::TargetScope::Workspace {
        return;
    }
    let Some(ws_raw) = profile
        .workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return;
    };
    let Ok(ws_root) = crate::backend::infrastructure::path_utils::expand_path(ws_raw) else {
        return;
    };
    let Ok(target_root) = crate::backend::application::mounting::targeting::target_dir(profile) else {
        return;
    };
    let filesystem = HostFilesystem::current();
    let mut current = target_root;
    while current != ws_root && filesystem.is_within(&current, &ws_root) {
        if crate::backend::infrastructure::runtime::config::ensure_test_filesystem_mutation_isolated(
            &current,
            "cleanup_workspace_target_dir",
        )
        .is_err()
        {
            break;
        }
        if fs::remove_dir(&current).is_err() {
            break;
        }
        let Some(parent) = current.parent() else {
            break;
        };
        current = parent.to_path_buf();
    }
}

pub(crate) fn remove_mounted_symlink_with_fs(
    filesystem: &dyn MountLinkFs,
    target_path: &Path,
) -> AppResult<()> {
    filesystem.remove_symlink(target_path)
}

pub async fn sync_asset_mount_observations(
    pool: &SqlitePool,
    asset_id: Option<&str>,
) -> AppResult<Vec<AssetMountStatus>> {
    repair_ghost_mount_symlinks_sqlx(pool, asset_id).await?;
    let statuses = scan_asset_mount_statuses_sqlx(pool, asset_id).await?;
    persist_asset_mount_observation_snapshot(pool, &statuses).await?;
    Ok(statuses)
}

pub async fn scan_asset_mount_statuses_sqlx(
    pool: &SqlitePool,
    asset_id: Option<&str>,
) -> AppResult<Vec<AssetMountStatus>> {
    scan_asset_mount_statuses_with_catalog_sqlx(pool, asset_id, None).await
}

pub async fn scan_asset_mount_statuses_with_catalog_sqlx(
    pool: &SqlitePool,
    asset_id: Option<&str>,
    catalog: Option<&crate::backend::application::mounting::target_catalog::TargetCatalog>,
) -> AppResult<Vec<AssetMountStatus>> {
    let (assets, profiles) = load_mount_status_inputs_sqlx(pool).await?;
    inspect_asset_mount_statuses_with_catalog(&assets, &profiles, asset_id, catalog)
}

pub async fn load_mount_status_inputs_sqlx(
    pool: &SqlitePool,
) -> AppResult<(Vec<Asset>, Vec<TargetProfile>)> {
    let assets = catalog_visible_assets_sqlx(pool, None).await?;
    let profiles =
        crate::backend::application::mounting::profile_ops::load_target_profiles_sqlx(pool).await?;
    Ok((assets, profiles))
}

pub async fn persist_asset_mount_observation_snapshot(
    pool: &SqlitePool,
    statuses: &[AssetMountStatus],
) -> AppResult<()> {
    let assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
    let profiles =
        crate::backend::application::mounting::profile_ops::load_target_profiles_sqlx(pool).await?;
    Ok(
        crate::backend::store::persist_asset_mount_snapshot_sqlx(
            pool, &assets, &profiles, statuses,
        )
        .await?,
    )
}

fn inspect_asset_mount_statuses_with_catalog(
    assets: &[Asset],
    profiles: &[TargetProfile],
    asset_id: Option<&str>,
    catalog: Option<&crate::backend::application::mounting::target_catalog::TargetCatalog>,
) -> AppResult<Vec<AssetMountStatus>> {
    let mut statuses = Vec::new();

    for asset in assets
        .iter()
        .filter(|asset| asset_id.is_none_or(|requested| requested == asset.id))
    {
        for profile in profiles {
            let legacy_paths = catalog
                .and_then(|cat| cat.descriptor(&profile.target_provider_id))
                .map(|descriptor| descriptor.legacy_paths.as_slice())
                .unwrap_or(&[]);
            let inspection = crate::backend::application::mounting::drivers::driver_for_target(
                profile,
            )
            .inspect_skill(profile, asset, legacy_paths)?;
            statuses.push(asset_mount_status(&asset.id, &profile.id, inspection));
        }
    }

    Ok(statuses)
}

pub fn asset_mount_status(
    asset_id: &str,
    profile_id: &str,
    inspection: crate::backend::application::mounting::targeting::MountInspection,
) -> AssetMountStatus {
    let display_target_dir = display_path_or_original(&inspection.target_dir);
    let display_target_path = display_path_or_original(&inspection.target_path);
    let display_linked_source = inspection
        .linked_source
        .as_deref()
        .map(display_path_or_original);
    AssetMountStatus {
        asset_id: asset_id.to_string(),
        profile_id: profile_id.to_string(),
        target_dir: inspection.target_dir,
        target_path: inspection.target_path,
        display_target_dir,
        display_target_path,
        display_linked_source,
        state: PhysicalMountStateDto::from(inspection.state),
        linked_source: inspection.linked_source,
        drift_reason: inspection.drift_reason,
    }
}

#[cfg(test)]
#[path = "mount_symlinks_tests.rs"]
mod tests;
