use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};

impl AppService {
    pub async fn open_for_engine() -> AppResult<Self> {
        if let Some(runtime) = crate::backend::infrastructure::runtime::current_process_runtime() {
            return Ok(Self::from_runtime(&runtime));
        }

        let config = crate::backend::infrastructure::runtime::RuntimeConfig::from_environment()?;
        let runtime = AppService::bootstrap_runtime(
            config.db_path,
            crate::backend::infrastructure::runtime::RuntimeRole::Cli,
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    /// Opens an already-initialized database strictly read-only for CLI query commands.
    /// Does not create directories/files, run migrations/seeds/repairs, or touch control plane.
    pub async fn open_readonly_for_engine() -> AppResult<Self> {
        let config = crate::backend::infrastructure::runtime::RuntimeConfig::from_environment()?;
        let runtime = AppService::bootstrap_readonly_runtime(
            config.db_path,
            crate::backend::infrastructure::runtime::RuntimeRole::Cli,
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    #[cfg(test)]
    pub async fn open_readonly_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime = AppService::bootstrap_readonly_runtime_isolated(
            db_path,
            crate::backend::infrastructure::runtime::RuntimeRole::Cli,
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    /// Bind a request to the process-level runtime without I/O.
    pub fn from_runtime(
        runtime: &std::sync::Arc<crate::backend::infrastructure::runtime::AppRuntime>,
    ) -> Self {
        use std::sync::Arc;
        let kernel = Arc::clone(runtime.kernel());
        let brand_icons =
            crate::backend::application::system::BrandIconsService::new(Arc::clone(&kernel));
        let skills = crate::backend::application::catalog::SkillsService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.skills()),
        );
        let memory_ref_store: Arc<dyn crate::backend::domain::system::ports::MemoryReferencePort> =
            Arc::new(
                crate::backend::application::memory::MemoryReferenceStore::new(Arc::clone(&kernel)),
            );
        let source_roots: Arc<dyn crate::backend::domain::system::ports::SourceRootLookupPort> =
            Arc::new(skills.clone());
        let generation_skills: Arc<
            dyn crate::backend::application::memory::generation_skill::GenerationSkillLibraryPort,
        > = Arc::new(skills.clone());
        let conversations = crate::backend::application::conversations::ConversationsService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.conversations()),
            memory_ref_store,
            Arc::clone(&source_roots),
        );
        let accounts = crate::backend::application::accounts::AccountsService::new(
            Arc::clone(&kernel),
            Arc::new(conversations.clone()),
        );
        let memory = crate::backend::application::memory::MemoryService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.memory()),
            Arc::clone(runtime.agents()),
            source_roots,
            generation_skills,
            Arc::new(conversations.clone()),
        );
        let web_bridge = crate::backend::application::web_bridge::WebBridgeService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.web_bridge()),
            accounts.clone(),
            conversations.clone(),
        );
        Self {
            runtime: runtime.clone(),
            db: runtime.db().clone(),
            db_path: runtime.db_path().to_path_buf(),
            agent_execution_port: runtime.agent_execution_port(),
            brand_icons,
            skills,
            accounts,
            conversations,
            memory,
            web_bridge,
        }
    }

    pub fn agent_execution_port(&self) -> std::sync::Arc<dyn agent_contracts::AgentExecutionPort> {
        self.agent_execution_port.clone()
    }

    /// Rebinds this service view onto a different execution port.
    ///
    /// This is the composition-root seam for hosts that hold an already-built
    /// `AppService` (the `aiwc` CLI) and want to install the provider control-plane
    /// execution bridge. `AppService` methods read the field directly, so both the
    /// field and any subsequent `from_runtime` views must observe the new port;
    /// callers that hold the runtime can also call
    /// [`crate::backend::infrastructure::runtime::AppRuntime::replace_execution_port`].
    pub fn with_execution_port(
        mut self,
        port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    ) -> Self {
        self.runtime.replace_execution_port(port.clone());
        self.agent_execution_port = port;
        self
    }

    #[cfg(test)]
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime = AppService::bootstrap_runtime_isolated(
            db_path,
            crate::backend::infrastructure::runtime::RuntimeRole::Cli,
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    #[cfg(test)]
    pub async fn open_with_db_path_and_execution_port(
        db_path: PathBuf,
        agent_execution_port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    ) -> AppResult<Self> {
        let service = Self::open_with_db_path(db_path).await?;
        let runtime =
            crate::backend::infrastructure::runtime::AppRuntime::for_test_with_execution_port(
                service.db_path.clone(),
                service.db.clone(),
                agent_execution_port.clone(),
            )
            .await;
        Ok(Self::from_runtime(&runtime))
    }

    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.db.pool()
    }

    pub fn read_pool(&self) -> &sqlx::SqlitePool {
        self.db.read_pool()
    }

    pub fn write_pool(&self) -> AppResult<&sqlx::SqlitePool> {
        self.db.write_pool().map_err(AppError::from)
    }

    pub async fn overview(&self) -> AppResult<AppOverview> {
        let pool = self.read_pool();
        Ok(AppOverview {
            source_count: crate::backend::store::count_rows_sqlx(pool, "skill_sources")
                .await
                .map_err(AppError::external)?,
            asset_count: crate::backend::store::count_rows_sqlx(pool, "skills")
                .await
                .map_err(AppError::external)?,
            profile_count: crate::backend::store::count_rows_sqlx(pool, "skill_mount_targets")
                .await
                .map_err(AppError::external)?,
            last_scan_status: crate::backend::store::latest_scan_status_sqlx(pool)
                .await
                .map_err(AppError::external)?,
        })
    }

    pub fn list_target_profile_descriptors(
        &self,
    ) -> AppResult<Vec<crate::backend::domain::TargetProfileDescriptor>> {
        self.skills.list_target_profile_descriptors()
    }

    pub async fn refresh_target_profile_descriptors(
        &self,
    ) -> AppResult<Vec<crate::backend::domain::TargetProfileDescriptor>> {
        self.skills.refresh_target_profile_descriptors().await
    }

    #[cfg(test)]
    pub async fn refresh_target_catalog(
        &self,
        descriptors: Vec<crate::backend::domain::TargetProfileDescriptor>,
    ) -> AppResult<std::sync::Arc<crate::backend::infrastructure::target_catalog::TargetCatalog>>
    {
        self.skills.refresh_target_catalog(descriptors).await
    }

    pub fn logs_get_snapshot(
        &self,
        file_name: Option<String>,
        line_limit: Option<usize>,
    ) -> AppResult<crate::backend::infrastructure::logs::LogSnapshot> {
        Ok(crate::backend::infrastructure::logs::logs_get_snapshot(
            file_name, line_limit,
        )?)
    }

    pub fn logs_open_log_directory(&self) -> AppResult<()> {
        Ok(crate::backend::infrastructure::logs::logs_open_log_directory()?)
    }

    pub fn logs_write_operation(
        &self,
        level: String,
        operation: String,
        message: String,
        fields: Option<BTreeMap<String, String>>,
    ) -> AppResult<()> {
        Ok(crate::backend::infrastructure::logs::logs_write_operation(
            level, operation, message, fields,
        )?)
    }

    pub fn app_settings_value(&self) -> Value {
        self.runtime.app_settings_value()
    }

    pub async fn get_app_settings(
        &self,
    ) -> AppResult<crate::backend::infrastructure::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file = if self.db.write_pool().is_err() {
            crate::backend::application::system::settings_persistence::get_app_settings_readonly_with_home_sqlx(
                self.read_pool(),
                Some(&home),
            )
            .await?
        } else {
            crate::backend::application::system::settings_persistence::get_app_settings_with_home_sqlx(
                self.db.pool(),
                Some(&home),
            )
            .await?
        };
        self.runtime
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }

    pub async fn initialize_app_locale_if_unset(
        &self,
        locale: crate::backend::infrastructure::app_settings::AppLocale,
    ) -> AppResult<crate::backend::infrastructure::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file =
            crate::backend::application::system::settings_persistence::initialize_app_locale_with_home_sqlx(
                self.db.pool(),
                locale,
                Some(&home),
            )
            .await?;
        self.runtime
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }

    /// Gentle non-blocking idle maintenance: passive WAL checkpoint + up to 500
    /// incremental freelist pages. Immediately skips if opened read-only or while
    /// a conversation import holds `conversation_import_gate`.
    pub async fn run_idle_database_maintenance(
        &self,
    ) -> AppResult<crate::backend::store::IdleMaintenanceReport> {
        self.runtime
            .kernel()
            .run_idle_database_maintenance(Some(self.runtime.conversations().import_gate()))
            .await
            .map_err(AppError::from)
    }

    /// Structural validation of the four AI business binding slots.
    pub(crate) fn validate_ai_business_bindings(&self, settings: &Value) -> AppResult<()> {
        validate_ai_business_bindings(settings)
    }

    pub async fn run_doctor(&self) -> AppResult<Value> {
        let home = self.runtime.config().home_dir.clone();
        let backup_root =
            crate::backend::application::catalog::catalog_ops::skill_backup_root_with_home_sqlx(
                self.db.pool(),
                Some(&home),
            )
            .await?;
        let runtime_statuses = self.list_conversation_adapter_runtime_statuses().await?;
        let (runtime_status, runtime_message) =
            conversation_runtime_doctor_summary(&runtime_statuses);
        let pool = self.read_pool();
        let source_count = crate::backend::store::count_rows_sqlx(pool, "skill_sources")
            .await
            .map_err(AppError::external)?;
        Ok(json!({
            "checks": [
                { "name": "database", "status": "pass", "message": self.db_path.to_string_lossy() },
                {
                    "name": "skill_backup_root",
                    "status": if backup_root.exists() { "pass" } else { "fail" },
                    "message": backup_root.to_string_lossy()
                },
                {
                    "name": "sources",
                    "status": "pass",
                    "message": format!("{source_count} sources")
                },
                {
                    "name": "conversation_adapter_runtimes",
                    "status": runtime_status,
                    "message": runtime_message,
                    "details": runtime_statuses
                }
            ]
        }))
    }
}

pub(crate) fn validate_ai_business_bindings(settings: &Value) -> AppResult<()> {
    let Some(bindings) = settings
        .get(crate::backend::infrastructure::app_settings_canonical::AI_BUSINESS_BINDINGS_KEY)
        .and_then(Value::as_object)
    else {
        return Ok(());
    };
    for (slot_id, value) in bindings {
        let Some(slot) = agent_contracts::AiBusinessSlot::parse(slot_id) else {
            return Err(AppError::Validation(format!(
                "ai_binding_slot_unknown: {slot_id}"
            )));
        };
        let Some(object) = value.as_object() else {
            return Err(AppError::Validation(format!(
                "ai_binding_invalid: {slot_id} must be an object"
            )));
        };
        let Some(instance_id) = object
            .get("providerInstanceId")
            .and_then(Value::as_str)
            .map(str::trim)
        else {
            return Err(AppError::Validation(format!(
                "ai_binding_invalid: {slot_id} providerInstanceId must be a string"
            )));
        };
        if !instance_id.is_empty()
            && agent_contracts::ProviderInstanceId::parse(instance_id).is_err()
        {
            return Err(AppError::Validation(format!(
                "ai_binding_invalid: {} providerInstanceId is not a valid instance slug",
                slot.as_str()
            )));
        }
        if let Some(model) = object.get("modelId") {
            if !model.is_null() && !model.is_string() {
                return Err(AppError::Validation(format!(
                    "ai_binding_invalid: {} modelId must be a string or null",
                    slot.as_str()
                )));
            }
        }
    }
    Ok(())
}

fn conversation_runtime_doctor_summary(
    runtime_statuses: &[crate::backend::infrastructure::conversations::ConversationAdapterRuntimeStatus],
) -> (&'static str, String) {
    let available_runtime_count = runtime_statuses
        .iter()
        .filter(|status| status.available)
        .count();
    let unavailable_required = runtime_statuses
        .iter()
        .filter(|status| status.required_version.is_some() && !status.available)
        .map(|status| {
            let requirement = status.required_version.as_deref().unwrap_or_default();
            format!("{:?} {requirement}", status.kind).to_ascii_lowercase()
        })
        .collect::<Vec<_>>();
    if unavailable_required.is_empty() {
        (
            "pass",
            format!(
                "{available_runtime_count}/{} runtimes available; all required conversation plugin runtimes available",
                runtime_statuses.len()
            ),
        )
    } else {
        (
            "warn",
            format!(
                "missing required conversation plugin runtimes: {}; {available_runtime_count}/{} runtimes available",
                unavailable_required.join(", "),
                runtime_statuses.len()
            ),
        )
    }
}

#[cfg(test)]
#[path = "system_tests.rs"]
mod tests;
