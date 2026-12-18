pub mod manifest_driver;
pub mod symlink_driver;

use crate::backend::application::mounting::targeting::MountInspection;
use crate::backend::application::AppResult;
use crate::backend::domain::{Asset, DeploymentStrategy, Source, TargetProfile, TargetReconcileResult};

pub trait MountDriver: Send + Sync {
    /// Strictly read-only physical state inspection (must never mutate disk).
    fn inspect_skill(
        &self,
        target: &TargetProfile,
        asset: &Asset,
        legacy_paths: &[String],
    ) -> AppResult<MountInspection>;

    /// Converge target disk state to match `enabled_assets` (respecting `dry_run`).
    fn reconcile_target(
        &self,
        target: &TargetProfile,
        enabled_assets: &[Asset],
        sources: &[Source],
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult>;

    /// Remove managed target projection / registration when disabled or retired.
    fn cleanup_target(
        &self,
        target: &TargetProfile,
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult>;
}

pub fn driver_for_target(target: &TargetProfile) -> Box<dyn MountDriver> {
    match target.deployment_strategy {
        DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge => {
            Box::new(manifest_driver::AntigravityManifestDriver)
        }
        DeploymentStrategy::SymlinkToSource
        | DeploymentStrategy::CopyToTarget
        | DeploymentStrategy::Render
        | DeploymentStrategy::Append => Box::new(symlink_driver::SymlinkMountDriver),
    }
}
