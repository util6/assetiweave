//! Adapters implementing the kernel ports consumed by memory/conversations.

use crate::service::SkillsService;
use asset_core::contracts::generation_skill::GenerationSkillLibraryPort;
use asset_core::contracts::ports::SourceRootLookupPort;
use asset_core::contracts::skill_invocation_ports::{
    TrackedSkillCatalogPort, TrackedSkillCatalogSnapshot, TrackedSkillDescriptor,
};
use asset_core::contracts::{AppError, AppErrorView, AppResult};
use asset_core::host::symlink_path::resolve_real_path_lossy;
use sqlx::Row;
use std::collections::{BTreeSet, HashMap};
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
pub struct SkillsTrackedCatalog {
    skills: SkillsService,
}

impl SkillsTrackedCatalog {
    pub fn new(skills: SkillsService) -> Self {
        Self { skills }
    }
}

impl SkillsService {
    pub(crate) async fn load_tracked_skill_catalog_snapshot(
        &self,
    ) -> AppResult<TrackedSkillCatalogSnapshot> {
        let pool = self.kernel.read_pool();
        let mount_rows = sqlx::query(crate::sql::LIST_ENABLED_SKILL_MOUNT_PROVIDERS)
            .fetch_all(pool)
            .await
            .map_err(AppError::external)?;

        let mut mounts_by_skill: HashMap<String, Vec<String>> = HashMap::new();
        for row in mount_rows {
            let skill_id: String = row.try_get("skill_id").map_err(AppError::external)?;
            let provider_id: String = row.try_get("provider_id").map_err(AppError::external)?;
            let entry = mounts_by_skill.entry(skill_id).or_default();
            if !entry.contains(&provider_id) {
                entry.push(provider_id);
            }
        }

        let skill_rows = sqlx::query(crate::sql::LIST_TRACKED_SKILLS)
            .fetch_all(pool)
            .await
            .map_err(AppError::external)?;

        let mut unique_paths = BTreeSet::new();
        let mut raw_rows = Vec::with_capacity(skill_rows.len());
        for row in skill_rows {
            let stored_path: String = row.try_get("stored_path").map_err(AppError::external)?;
            let trimmed = stored_path.trim();
            if !trimmed.is_empty() {
                unique_paths.insert(trimmed.to_string());
            }
            raw_rows.push((row, stored_path));
        }

        let resolved_paths: HashMap<String, Option<String>> = if unique_paths.is_empty() {
            HashMap::new()
        } else {
            tokio::task::spawn_blocking(move || {
                let mut resolved = HashMap::with_capacity(unique_paths.len());
                for path in unique_paths {
                    let canonical = resolve_real_path_lossy(&path).canonical_path;
                    resolved.insert(path, canonical);
                }
                resolved
            })
            .await
            .map_err(AppError::external)?
        };

        let mut skills = Vec::with_capacity(raw_rows.len());
        for (row, stored_path) in raw_rows {
            let skill_id: String = row.try_get("id").map_err(AppError::external)?;
            let resolved_real_path = resolved_paths.get(stored_path.trim()).cloned().flatten();
            let mounted_provider_ids = mounts_by_skill.remove(&skill_id).unwrap_or_default();
            skills.push(TrackedSkillDescriptor {
                skill_id,
                slug: row.try_get("slug").map_err(AppError::external)?,
                name: row.try_get("name").map_err(AppError::external)?,
                source_id: row.try_get("source_id").map_err(AppError::external)?,
                source_name: row.try_get("source_name").map_err(AppError::external)?,
                origin_type: row.try_get("origin_type").map_err(AppError::external)?,
                relative_path: row.try_get("relative_path").map_err(AppError::external)?,
                stored_path,
                entry_file: row.try_get("entry_file").map_err(AppError::external)?,
                resolved_real_path,
                git_remote_url: row.try_get("git_remote_url").map_err(AppError::external)?,
                mounted_provider_ids,
            });
        }

        let remappings =
            crate::catalog::remapping_repo::list_skill_local_path_remappings_sqlx(pool)
                .await
                .map_err(AppError::external)?;

        Ok(TrackedSkillCatalogSnapshot { skills, remappings })
    }
}

#[async_trait::async_trait]
impl TrackedSkillCatalogPort for SkillsTrackedCatalog {
    async fn load_tracked_skill_catalog(&self) -> AppResult<TrackedSkillCatalogSnapshot> {
        self.skills.load_tracked_skill_catalog_snapshot().await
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
    fn generation_system_skill_root(&self) -> asset_core::contracts::AppResult<PathBuf> {
        self.skills.generation_system_skill_root()
    }

    async fn generation_skill_backup_root(&self) -> asset_core::contracts::AppResult<PathBuf> {
        self.skills.generation_skill_backup_root().await
    }

    async fn refresh_generation_skill_sources(&self) -> asset_core::contracts::AppResult<()> {
        self.skills.refresh_generation_skill_sources().await
    }

    async fn validate_generation_skill_asset_id(
        &self,
        asset_id: &str,
    ) -> asset_core::contracts::AppResult<()> {
        self.skills
            .validate_generation_skill_asset(asset_id)
            .await
            .map(|_| ())
    }
}
