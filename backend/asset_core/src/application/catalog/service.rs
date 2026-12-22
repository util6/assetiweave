use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::TargetProfileDescriptor;
use crate::backend::infrastructure::runtime::{KernelRuntime, SkillsRuntime};
use crate::backend::infrastructure::target_catalog::TargetCatalog;
use std::sync::Arc;

#[derive(Clone)]
pub struct SkillsService {
    pub(crate) kernel: Arc<KernelRuntime>,
    pub(crate) skills: Arc<SkillsRuntime>,
}

impl SkillsService {
    pub fn new(kernel: Arc<KernelRuntime>, skills: Arc<SkillsRuntime>) -> Self {
        Self { kernel, skills }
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
        crate::backend::application::system::defaults::seed_defaults_with_catalog(
            self.kernel.pool(),
            &catalog,
        )
        .await?;
        Ok(self.skills.publish_target_catalog(catalog))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn refresh_target_catalog(
        &self,
        descriptors: Vec<TargetProfileDescriptor>,
    ) -> AppResult<Arc<TargetCatalog>> {
        let catalog = TargetCatalog::from_descriptors(descriptors)?;
        crate::backend::application::system::defaults::seed_defaults_with_catalog(
            self.kernel.pool(),
            &catalog,
        )
        .await?;
        Ok(self.skills.publish_target_catalog(catalog))
    }

    #[allow(dead_code)]
    pub(crate) fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    #[allow(dead_code)]
    pub(crate) fn map_task_err(
        error: crate::backend::infrastructure::error::InfraError,
    ) -> AppError {
        AppError::from(error)
    }
}
