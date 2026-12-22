use std::path::PathBuf;

use crate::backend::application::AppResult;

/// Port through which memory generation skill workflows reach the skill library.
///
/// The implementation lives in the skills slice so memory never imports the
/// catalog application or storage modules directly.
#[async_trait::async_trait]
pub trait GenerationSkillLibraryPort: Send + Sync {
    fn generation_system_skill_root(&self) -> AppResult<PathBuf>;
    async fn generation_skill_backup_root(&self) -> AppResult<PathBuf>;
    async fn refresh_generation_skill_sources(&self) -> AppResult<()>;
    async fn validate_generation_skill_asset_id(&self, asset_id: &str) -> AppResult<()>;
}

pub const MEMORY_GENERATION_SKILL_ID: &str = "assetiweave.memory-generation";
pub const MAX_SKILL_FILE_SIZE_BYTES: u64 = 131_072; // 128 KB
