//! Adapters implementing the kernel ports consumed by memory/conversations.

use crate::service::catalog::service::SkillsService;
use asset_core::application::memory::generation_skill::GenerationSkillLibraryPort;
use asset_core::domain::system::ports::SourceRootLookupPort;
use asset_core::domain::AppErrorView;
use std::path::PathBuf;

#[derive(Clone)]
pub struct SkillsSourceRootLookup {
    skills: SkillsService,
}

impl SkillsSourceRootLookup {
    pub fn new(skills: SkillsService) -> Self {
        Self { skills }
    }
}

#[async_trait::async_trait]
impl SourceRootLookupPort for SkillsSourceRootLookup {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        self.skills.list_registered_repo_roots().await
    }
}

#[derive(Clone)]
pub struct SkillsGenerationLibrary {
    skills: SkillsService,
}

impl SkillsGenerationLibrary {
    pub fn new(skills: SkillsService) -> Self {
        Self { skills }
    }
}

#[async_trait::async_trait]
impl GenerationSkillLibraryPort for SkillsGenerationLibrary {
    fn generation_system_skill_root(&self) -> asset_core::application::AppResult<PathBuf> {
        self.skills.generation_system_skill_root()
    }

    async fn generation_skill_backup_root(&self) -> asset_core::application::AppResult<PathBuf> {
        self.skills.generation_skill_backup_root().await
    }

    async fn refresh_generation_skill_sources(&self) -> asset_core::application::AppResult<()> {
        self.skills.refresh_generation_skill_sources().await
    }

    async fn validate_generation_skill_asset_id(
        &self,
        asset_id: &str,
    ) -> asset_core::application::AppResult<()> {
        self.skills
            .validate_generation_skill_asset(asset_id)
            .await
            .map(|_| ())
    }
}
