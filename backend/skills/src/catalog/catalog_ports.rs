use crate::service::SkillsService;
use asset_core::contracts::ports::SourceRootLookupPort;
use asset_core::contracts::AppErrorView;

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
