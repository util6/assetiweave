use super::service::MemoryService;
use crate::backend::application::prelude::*;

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

impl MemoryService {
    /// 验证 Memory 设置完整性，包括 schedule 与 generation skill (M35-SKILL-06, M35-UI-07)
    pub async fn validate_memory_settings(&self, settings_val: &Value) -> AppResult<()> {
        let Some(memory_val) = settings_val.get("memory") else {
            return Ok(());
        };

        if let Ok(memory_settings) = serde_json::from_value::<
            crate::backend::infrastructure::app_settings::MemorySettings,
        >(memory_val.clone())
        {
            memory_settings.validate_schedule()?;

            if let Some(ref asset_id) = memory_settings.generation_skill_asset_id {
                let trimmed = asset_id.trim();
                if !trimmed.is_empty() && trimmed != MEMORY_GENERATION_SKILL_ID {
                    self.generation_skills.validate_generation_skill_asset_id(trimmed).await?;
                }
            }
        }
        Ok(())
    }
}
