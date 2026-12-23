use crate::service::SkillsService;
use asset_core::contracts::generation_skill::GenerationSkillLibraryPort;
use asset_core::contracts::ports::SourceRootLookupPort;
use asset_core::contracts::AppErrorView;
use asset_core::contracts::AppResult;

#[async_trait::async_trait]
impl SourceRootLookupPort for SkillsService {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        crate::catalog::source_repo::load_sources_sqlx(self.kernel.pool())
            .await
            .map(|sources| {
                sources
                    .into_iter()
                    .filter_map(|source| source.repo_root)
                    .collect()
            })
            .map_err(|error| asset_core::contracts::AppError::from(error).view())
    }
}

#[async_trait::async_trait]
impl GenerationSkillLibraryPort for SkillsService {
    fn generation_system_skill_root(&self) -> AppResult<std::path::PathBuf> {
        super::builtin_skills::system_skill_root()
    }

    async fn generation_skill_backup_root(&self) -> AppResult<std::path::PathBuf> {
        super::catalog_ops::skill_backup_root_sqlx(self.kernel.pool()).await
    }

    async fn refresh_generation_skill_sources(&self) -> AppResult<()> {
        super::source_scanner::refresh_all_sources(self.kernel.pool())
            .await
            .map(|_| ())
    }

    async fn validate_generation_skill_asset_id(&self, asset_id: &str) -> AppResult<()> {
        self.validate_generation_skill_asset(asset_id)
            .await
            .map(|_| ())
    }
}
