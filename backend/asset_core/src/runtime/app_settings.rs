use agent_contracts::AiBusinessSlot;

use crate::contracts::InfraError;
use crate::contracts::InfraResult;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CONFIG_FILE_NAME: &str = "config.json";
pub const CONVERSATION_ADAPTER_DIR_NAME: &str = "conversation-adapters";
pub const SETTINGS_SCHEMA_VERSION: u32 = 4;
pub const DEFAULT_AI_RUNTIME_CLI: &str = "opencode";
pub const DEFAULT_CONVERSATION_FULL_SYNC_ON_STARTUP: bool = true;
pub const DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE: &str = "简体中文";
pub const CUSTOM_INSTRUCTIONS_MAX_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AppLocale {
    Zh,
    En,
}

impl AppLocale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AppSettingsFile {
    pub config_dir: String,
    pub config_path: String,
    pub conversation_adapter_dir: String,
    pub display_config_dir: String,
    pub display_config_path: String,
    pub display_conversation_adapter_dir: String,
    pub settings: Value,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsDocument {
    pub schema_version: u32,
    pub settings: Value,
}

impl AppSettingsDocument {
    pub fn new(settings: Value) -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            settings,
        }
    }
}

fn default_recent_window_hours() -> u32 {
    48
}

fn default_watermark_time_1() -> String {
    "02:00".to_string()
}

fn default_watermark_time_2() -> String {
    "14:00".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySettings {
    #[serde(default = "default_true")]
    pub generation_enabled: bool,
    #[serde(default = "default_true")]
    pub usage_enabled: bool,
    #[serde(default = "default_recent_window_hours")]
    pub recent_window_hours: u32,
    #[serde(default = "default_watermark_time_1")]
    pub watermark_time_1: String,
    #[serde(default = "default_watermark_time_2")]
    pub watermark_time_2: String,
    #[serde(default)]
    pub generation_skill_asset_id: Option<String>,
    #[serde(default)]
    pub excluded_session_ids: Vec<String>,
    #[serde(default)]
    pub excluded_source_ids: Vec<String>,
}

fn is_valid_hh_mm(time_str: &str) -> bool {
    let parts: Vec<&str> = time_str.split(':').collect();
    if parts.len() != 2 {
        return false;
    }
    let Ok(h) = parts[0].parse::<u32>() else {
        return false;
    };
    let Ok(m) = parts[1].parse::<u32>() else {
        return false;
    };
    h < 24 && m < 60 && parts[0].len() == 2 && parts[1].len() == 2
}

impl MemorySettings {
    pub fn validate_schedule(&self) -> InfraResult<()> {
        if self.recent_window_hours != 24
            && self.recent_window_hours != 48
            && self.recent_window_hours != 72
        {
            return Err(InfraError::Validation(format!(
                "MEMORY_SCHEDULE_INVALID: invalid window hours {}, allowed: 24, 48, 72",
                self.recent_window_hours
            )));
        }
        if !is_valid_hh_mm(&self.watermark_time_1) {
            return Err(InfraError::Validation(format!(
                "MEMORY_SCHEDULE_INVALID: invalid watermark_time_1 format: {}",
                self.watermark_time_1
            )));
        }
        if !is_valid_hh_mm(&self.watermark_time_2) {
            return Err(InfraError::Validation(format!(
                "MEMORY_SCHEDULE_INVALID: invalid watermark_time_2 format: {}",
                self.watermark_time_2
            )));
        }
        if self.watermark_time_1 == self.watermark_time_2 {
            return Err(InfraError::Validation(
                "MEMORY_SCHEDULE_INVALID: watermark_time_1 and watermark_time_2 cannot be identical"
                    .to_string(),
            ));
        }
        Ok(())
    }
}

fn default_true() -> bool {
    true
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            generation_enabled: true,
            usage_enabled: true,
            recent_window_hours: 48,
            watermark_time_1: "02:00".to_string(),
            watermark_time_2: "14:00".to_string(),
            generation_skill_asset_id: None,
            excluded_session_ids: Vec::new(),
            excluded_source_ids: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationsSettings {
    #[serde(default = "default_conversation_full_sync")]
    pub auto_full_sync_on_startup: bool,
    #[serde(default)]
    pub web_account_keep_alive_enabled: bool,
}

fn default_conversation_full_sync() -> bool {
    DEFAULT_CONVERSATION_FULL_SYNC_ON_STARTUP
}

impl Default for ConversationsSettings {
    fn default() -> Self {
        Self {
            auto_full_sync_on_startup: DEFAULT_CONVERSATION_FULL_SYNC_ON_STARTUP,
            web_account_keep_alive_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBusinessBindingSetting {
    /// Bound runtime instance id. Kept verbatim as a migration input: whether it still
    /// resolves in the control plane is decided at the business boundary, never here.
    #[serde(default)]
    pub provider_instance_id: String,
    /// Model override; empty/`null` follows the bound instance's default model.
    #[serde(default)]
    pub model_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IconRegistrySettings {
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub last_synced_at: Option<String>,
    #[serde(default)]
    pub last_synced_count: Option<u64>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn default_translation_target_language() -> String {
    DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTranslationSettings {
    #[serde(default = "default_translation_target_language")]
    pub target_language: String,
    #[serde(default)]
    pub custom_instructions: Option<String>,
}

impl Default for ConversationTranslationSettings {
    fn default() -> Self {
        Self {
            target_language: default_translation_target_language(),
            custom_instructions: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptOptimizationSettings {
    #[serde(default)]
    pub custom_instructions: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackendSettings {
    #[serde(default)]
    pub memory: MemorySettings,
    #[serde(default)]
    pub conversations: ConversationsSettings,
    #[serde(default)]
    pub conversation_translation: ConversationTranslationSettings,
    #[serde(default)]
    pub prompt_optimization: PromptOptimizationSettings,
    #[serde(default)]
    pub icon_registry: IconRegistrySettings,
    #[serde(default)]
    pub ai_business_bindings: std::collections::BTreeMap<String, AiBusinessBindingSetting>,
    #[serde(default)]
    pub capability_overrides: std::collections::BTreeMap<String, AiBusinessBindingSetting>,
    #[serde(default)]
    pub locale: Option<AppLocale>,
    #[serde(default)]
    pub column_layouts: std::collections::BTreeMap<String, Vec<f64>>,
}

fn merge_object_slice(root: &mut serde_json::Map<String, Value>, key: &str, value: Value) {
    let Value::Object(slice) = value else {
        root.insert(key.to_string(), value);
        return;
    };
    if let Some(existing) = root.get_mut(key).and_then(Value::as_object_mut) {
        for (field, field_value) in slice {
            existing.insert(field, field_value);
        }
    } else {
        root.insert(key.to_string(), Value::Object(slice));
    }
}

impl BackendSettings {
    pub fn from_document(document: &AppSettingsDocument) -> InfraResult<Self> {
        Self::from_value(&document.settings)
    }

    pub fn from_value(value: &Value) -> InfraResult<Self> {
        serde_json::from_value(value.clone())
            .map_err(|error| InfraError::Validation(format!("invalid settings document: {error}")))
    }

    pub fn merge_into_document(
        &self,
        mut document: AppSettingsDocument,
    ) -> InfraResult<AppSettingsDocument> {
        let root = document.settings.as_object_mut().ok_or_else(|| {
            InfraError::Validation("settings root must be a JSON object".to_string())
        })?;

        merge_object_slice(
            root,
            "memory",
            serde_json::to_value(&self.memory).map_err(InfraError::external)?,
        );
        if root.contains_key("conversations")
            || self.conversations != ConversationsSettings::default()
        {
            merge_object_slice(
                root,
                "conversations",
                serde_json::to_value(&self.conversations).map_err(InfraError::external)?,
            );
        }
        if root.contains_key("conversationTranslation")
            || self.conversation_translation != ConversationTranslationSettings::default()
        {
            merge_object_slice(
                root,
                "conversationTranslation",
                serde_json::to_value(&self.conversation_translation)
                    .map_err(InfraError::external)?,
            );
        }
        if root.contains_key("promptOptimization")
            || self.prompt_optimization != PromptOptimizationSettings::default()
        {
            merge_object_slice(
                root,
                "promptOptimization",
                serde_json::to_value(&self.prompt_optimization).map_err(InfraError::external)?,
            );
        }
        if root.contains_key("iconRegistry")
            || self.icon_registry != IconRegistrySettings::default()
        {
            merge_object_slice(
                root,
                "iconRegistry",
                serde_json::to_value(&self.icon_registry).map_err(InfraError::external)?,
            );
        }
        root.insert(
            "aiBusinessBindings".to_string(),
            serde_json::to_value(&self.ai_business_bindings).map_err(InfraError::external)?,
        );
        if root.contains_key("capabilityOverrides") || !self.capability_overrides.is_empty() {
            root.insert(
                "capabilityOverrides".to_string(),
                serde_json::to_value(&self.capability_overrides).map_err(InfraError::external)?,
            );
        }
        root.insert(
            "locale".to_string(),
            serde_json::to_value(self.locale).map_err(InfraError::external)?,
        );
        root.insert(
            "columnLayouts".to_string(),
            serde_json::to_value(&self.column_layouts).map_err(InfraError::external)?,
        );

        Ok(document)
    }

    pub fn is_memory_generation_enabled(&self) -> bool {
        self.memory.generation_enabled
    }

    pub fn is_memory_usage_enabled(&self) -> bool {
        self.memory.usage_enabled
    }

    pub fn is_session_excluded(&self, session_id: &str) -> bool {
        self.memory
            .excluded_session_ids
            .iter()
            .any(|id| id == session_id)
    }

    pub fn is_source_excluded(&self, source_id: &str) -> bool {
        self.memory
            .excluded_source_ids
            .iter()
            .any(|id| id == source_id)
    }

    pub fn auto_full_sync_on_startup(&self) -> bool {
        self.conversations.auto_full_sync_on_startup
    }

    pub fn web_account_keep_alive_enabled(&self) -> bool {
        self.conversations.web_account_keep_alive_enabled
    }

    /// Reads one slot's persisted binding.
    ///
    /// There is deliberately **no** cross-slot fallback here: the retired memory slots used
    /// to fall back to each other in a loop, which is exactly the silent substitution #407
    /// removes. A missing slot is a missing slot.
    pub fn ai_business_binding(&self, slot: AiBusinessSlot) -> Option<&AiBusinessBindingSetting> {
        self.ai_business_bindings.get(slot.as_str())
    }
}

pub use super::app_settings_canonical::*;
pub use super::app_settings_io::*;

#[cfg(test)]
#[path = "app_settings_tests.rs"]
mod tests;
