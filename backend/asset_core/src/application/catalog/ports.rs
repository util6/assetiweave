use super::service::SkillsService;
use crate::backend::application::memory::generation_skill::GenerationSkillLibraryPort;
use crate::backend::application::AppResult;
use crate::backend::domain::system::ports::SourceRootLookupPort;
use crate::backend::domain::{AppErrorView, Asset, AssetKind, CatalogAsset, Source};

#[async_trait::async_trait]
impl SourceRootLookupPort for SkillsService {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        crate::backend::store::load_sources_sqlx(self.kernel.pool())
            .await
            .map(|sources| {
                sources
                    .into_iter()
                    .filter_map(|source| source.repo_root)
                    .collect()
            })
            .map_err(|error| crate::backend::application::AppError::from(error).view())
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

    async fn load_generation_skill_assets(&self) -> AppResult<Vec<Asset>> {
        Ok(crate::backend::store::load_assets_sqlx(self.kernel.pool(), None).await?)
    }

    async fn load_generation_skill_sources(&self) -> AppResult<Vec<Source>> {
        Ok(crate::backend::store::load_sources_sqlx(self.kernel.pool()).await?)
    }

    async fn load_generation_skill_catalog_assets(&self) -> AppResult<Vec<CatalogAsset>> {
        super::catalog_ops::catalog_assets_sqlx(self.kernel.pool(), Some(AssetKind::Skill)).await
    }
}
