use crate::mounting::TargetProfileDescriptor;
use crate::runtime::SkillsRuntime;
use crate::target_catalog::TargetCatalog;
use asset_core::contracts::skill_invocation_ports::{
    SkillInvocationStatsPort, SkillInvocationStatsSummary, SkillLocalPathRemappingEntry,
};
use asset_core::contracts::{AppError, AppResult};
use asset_core::runtime::KernelRuntime;
use std::sync::Arc;

#[derive(Clone)]
pub struct SkillsService {
    pub(crate) kernel: Arc<KernelRuntime>,
    pub(crate) skills: Arc<SkillsRuntime>,
    pub(crate) skill_invocation_stats: Arc<dyn SkillInvocationStatsPort>,
}

impl SkillsService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        skills: Arc<SkillsRuntime>,
        skill_invocation_stats: Arc<dyn SkillInvocationStatsPort>,
    ) -> Self {
        Self {
            kernel,
            skills,
            skill_invocation_stats,
        }
    }

    pub async fn get_skill_invocation_stats(&self) -> AppResult<SkillInvocationStatsSummary> {
        let snapshot = self.load_tracked_skill_catalog_snapshot().await?;
        self.skill_invocation_stats
            .summarize_skill_invocations(&snapshot)
            .await
    }

    pub async fn list_skill_local_path_remappings(
        &self,
    ) -> AppResult<Vec<SkillLocalPathRemappingEntry>> {
        crate::catalog::remapping_repo::list_skill_local_path_remappings_sqlx(
            self.kernel.read_pool(),
        )
        .await
        .map_err(AppError::external)
    }

    pub async fn save_skill_local_path_remapping(
        &self,
        raw_path: String,
        target_skill_id: String,
    ) -> AppResult<SkillLocalPathRemappingEntry> {
        crate::catalog::remapping_repo::save_skill_local_path_remapping_sqlx(
            self.kernel.pool(),
            &raw_path,
            &target_skill_id,
        )
        .await
    }

    pub async fn delete_skill_local_path_remapping(&self, raw_path: String) -> AppResult<bool> {
        crate::catalog::remapping_repo::delete_skill_local_path_remapping_sqlx(
            self.kernel.pool(),
            &raw_path,
        )
        .await
    }

    pub fn list_target_profile_descriptors(&self) -> AppResult<Vec<TargetProfileDescriptor>> {
        Ok(self.skills.target_catalog().descriptors().to_vec())
    }

    pub async fn refresh_target_profile_descriptors(
        &self,
    ) -> AppResult<Vec<TargetProfileDescriptor>> {
        Ok(self
            .refresh_target_catalog_from_disk()
            .await?
            .descriptors()
            .to_vec())
    }

    async fn refresh_target_catalog_from_disk(&self) -> AppResult<Arc<TargetCatalog>> {
        let catalog = TargetCatalog::load_with_overrides(self.skills.target_catalog_dir())?;
        crate::defaults::defaults::seed_skill_defaults_with_catalog(self.kernel.pool(), &catalog)
            .await?;
        Ok(self.skills.publish_target_catalog(catalog))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn refresh_target_catalog(
        &self,
        descriptors: Vec<TargetProfileDescriptor>,
    ) -> AppResult<Arc<TargetCatalog>> {
        let catalog = TargetCatalog::from_descriptors(descriptors)?;
        crate::defaults::defaults::seed_skill_defaults_with_catalog(self.kernel.pool(), &catalog)
            .await?;
        Ok(self.skills.publish_target_catalog(catalog))
    }

    #[allow(dead_code)]
    pub(crate) fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    #[allow(dead_code)]
    pub(crate) fn map_task_err(error: asset_core::contracts::InfraError) -> AppError {
        AppError::from(error)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
