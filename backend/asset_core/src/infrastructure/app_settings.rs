use agent_contracts::AiBusinessSlot;

use crate::backend::{
    infrastructure::{InfraError, InfraResult},
    store,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const CONFIG_FILE_NAME: &str = "config.json";
pub const CONVERSATION_ADAPTER_DIR_NAME: &str = "conversation-adapters";
pub const SETTINGS_SCHEMA_VERSION: u32 = 4;
pub const DEFAULT_AI_RUNTIME_CLI: &str = "opencode";
pub const DEFAULT_CONVERSATION_FULL_SYNC_ON_STARTUP: bool = true;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackendSettings {
    #[serde(default)]
    pub memory: MemorySettings,
    #[serde(default)]
    pub conversations: ConversationsSettings,
    #[serde(default)]
    pub icon_registry: IconRegistrySettings,
    #[serde(default)]
    pub ai_business_bindings: std::collections::BTreeMap<String, AiBusinessBindingSetting>,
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

pub async fn get_app_settings_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<AppSettingsFile> {
    get_app_settings_with_home_sqlx(pool, None).await
}

pub async fn get_app_settings_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let settings = load_or_import_app_settings_with_home_sqlx(pool, explicit_home).await?;
    Ok(paths.into_file(settings))
}

pub async fn save_app_settings_sqlx(
    pool: &sqlx::SqlitePool,
    settings: Value,
) -> InfraResult<AppSettingsFile> {
    save_app_settings_with_home_sqlx(pool, settings, None).await
}

pub async fn save_app_settings_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    settings: Value,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    save_app_settings_inner(pool, false, settings, explicit_home).await
}

/// Settings save that also bumps the `settings` state revision (#345 / ADR-0027).
///
/// Used by the business boundary (`AppService::save_app_settings`); internal
/// startup/agent-market writes keep the plain variant and bump nothing.
pub async fn save_app_settings_with_revision_and_home_sqlx(
    pool: &sqlx::SqlitePool,
    settings: Value,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    save_app_settings_inner(pool, true, settings, explicit_home).await
}

async fn save_app_settings_inner(
    pool: &sqlx::SqlitePool,
    bump_revision: bool,
    settings: Value,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let settings = canonicalize_settings(settings)?;
    // Validate known typed slices
    let typed = BackendSettings::from_value(&settings)?;
    // Merge known typed slices into the raw document to ensure unknown fields round-trip
    let document = AppSettingsDocument::new(settings);
    let merged = typed.merge_into_document(document)?;

    if bump_revision {
        store::save_app_settings_with_revision_sqlx(
            pool,
            SETTINGS_SCHEMA_VERSION,
            &merged.settings,
        )
        .await?;
    } else {
        store::save_app_settings_sqlx(pool, SETTINGS_SCHEMA_VERSION, &merged.settings).await?;
    }
    let persisted = load_or_import_app_settings_with_home_sqlx(pool, explicit_home).await?;
    let canonical = canonicalize_settings(persisted)?;
    Ok(paths.into_file(canonical))
}

pub async fn initialize_app_locale_sqlx(
    pool: &sqlx::SqlitePool,
    locale: AppLocale,
) -> InfraResult<AppSettingsFile> {
    initialize_app_locale_with_home_sqlx(pool, locale, None).await
}

pub async fn initialize_app_locale_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    locale: AppLocale,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let _ = load_or_import_app_settings_with_home_sqlx(pool, explicit_home).await?;
    let settings = store::initialize_app_locale_sqlx(pool, locale.as_str()).await?;
    let canonical = canonicalize_settings(settings)?;
    Ok(paths.into_file(canonical))
}

pub async fn read_app_settings_value_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<Value> {
    load_or_import_app_settings_sqlx(pool).await
}

/// Pure read-only settings load: never creates directories, never imports or writes back.
pub async fn load_app_settings_readonly_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<Value> {
    if let Some((schema_version, stored)) = store::load_app_settings_sqlx(pool).await? {
        if schema_version > SETTINGS_SCHEMA_VERSION {
            return Err(InfraError::Validation(format!(
                "settings schema version {schema_version} is newer than supported version {SETTINGS_SCHEMA_VERSION}"
            )));
        }
        return canonicalize_settings(stored);
    }
    canonicalize_settings(default_document().settings)
}

/// Pure read-only variant of `get_app_settings_with_home_sqlx` with zero filesystem or DB writes.
pub async fn get_app_settings_readonly_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<AppSettingsFile> {
    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    let settings = load_app_settings_readonly_sqlx(pool).await?;
    Ok(paths.into_file(settings))
}

/// Load the authoritative SQLite settings row. The legacy JSON document is
/// consulted exactly once, only when the row does not exist yet.
pub async fn load_or_import_app_settings_sqlx(pool: &sqlx::SqlitePool) -> InfraResult<Value> {
    load_or_import_app_settings_with_home_sqlx(pool, None).await
}

pub async fn load_or_import_app_settings_with_home_sqlx(
    pool: &sqlx::SqlitePool,
    explicit_home: Option<&std::path::Path>,
) -> InfraResult<Value> {
    if let Some((schema_version, stored)) = store::load_app_settings_sqlx(pool).await? {
        if schema_version > SETTINGS_SCHEMA_VERSION {
            return Err(InfraError::Validation(format!(
                "settings schema version {schema_version} is newer than supported version {SETTINGS_SCHEMA_VERSION}"
            )));
        }
        let settings = canonicalize_settings(stored)?;
        if schema_version < SETTINGS_SCHEMA_VERSION {
            store::save_app_settings_sqlx(pool, SETTINGS_SCHEMA_VERSION, &settings).await?;
        }
        return Ok(settings);
    }

    let paths = match explicit_home {
        Some(home) => app_settings_paths_at(home),
        None => app_settings_paths()?,
    };
    ensure_settings_dirs(&paths)?;
    let document = match read_settings_document(&paths.config_path) {
        Ok(doc) => doc,
        Err(err) => {
            tracing::warn!(
                "Failed to read legacy settings document from {:?}: {err}; falling back to default",
                paths.config_path
            );
            default_document()
        }
    };
    let imported = canonicalize_settings(document.settings)?;
    store::save_app_settings_sqlx(pool, SETTINGS_SCHEMA_VERSION, &imported).await?;
    Ok(imported)
}

pub use super::app_settings_canonical::*;
pub use super::app_settings_io::*;

#[cfg(test)]
#[path = "app_settings_tests.rs"]
mod tests;
