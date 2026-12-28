use crate::skills::*;
use crate::AppService;
use asset_core::contracts::{AppError, AppResult};
use serde_json::{json, Value};
use std::collections::BTreeMap;
#[cfg(any(test, feature = "test-support"))]
use std::path::PathBuf;

impl AppService {
    pub async fn open_for_engine() -> AppResult<Self> {
        if let Some(runtime) = crate::current_process_runtime() {
            return Ok(Self::from_runtime(&runtime));
        }

        let config = asset_core::runtime::RuntimeConfig::from_environment()?;
        let runtime =
            AppService::bootstrap_runtime(config.db_path, crate::RuntimeRole::Cli).await?;
        Ok(Self::from_runtime(&runtime))
    }

    /// Opens an already-initialized database strictly read-only for CLI query commands.
    /// Does not create directories/files, run migrations/seeds/repairs, or touch control plane.
    pub async fn open_readonly_for_engine() -> AppResult<Self> {
        let config = asset_core::runtime::RuntimeConfig::from_environment()?;
        let runtime =
            AppService::bootstrap_readonly_runtime(config.db_path, crate::RuntimeRole::Cli).await?;
        Ok(Self::from_runtime(&runtime))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn open_readonly_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime =
            AppService::bootstrap_readonly_runtime_isolated(db_path, crate::RuntimeRole::Cli)
                .await?;
        Ok(Self::from_runtime(&runtime))
    }

    /// Bind a request to the process-level runtime without I/O.
    pub fn from_runtime(runtime: &std::sync::Arc<crate::AppHost>) -> Self {
        use std::sync::Arc;
        let kernel = Arc::clone(runtime.kernel());
        #[cfg(feature = "desktop-slices")]
        let brand_icons = crate::brand_icons::BrandIconsService::new(Arc::clone(&kernel));
        let skill_invocation_stats: Arc<dyn asset_core::contracts::SkillInvocationStatsPort> =
            Arc::new(
                crate::conversations::ConversationsSkillInvocationStats::new(Arc::clone(&kernel)),
            );
        let skills = crate::skills::SkillsService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.skills()),
            skill_invocation_stats,
        );
        let memory_ref_store: Arc<dyn asset_core::contracts::ports::MemoryReferencePort> = Arc::new(
            crate::memory::MemoryReferenceStore::new(Arc::clone(&kernel)),
        );
        let source_roots: Arc<dyn asset_core::contracts::ports::SourceRootLookupPort> =
            Arc::new(crate::skills::SkillsSourceRootLookup::new(skills.clone()));
        let generation_skills: Arc<
            dyn asset_core::contracts::generation_skill::GenerationSkillLibraryPort,
        > = Arc::new(crate::skills::SkillsGenerationLibrary::new(skills.clone()));
        let tracked_skills: Arc<dyn asset_core::contracts::TrackedSkillCatalogPort> =
            Arc::new(crate::skills::SkillsTrackedCatalog::new(skills.clone()));
        let conversation_search =
            crate::conversation_search::ConversationSearchService::new(Arc::clone(&kernel));
        let conversations = crate::conversations::ConversationsService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.conversations()),
            memory_ref_store,
            Arc::clone(&source_roots),
            Arc::new(conversation_search.clone()),
            tracked_skills,
        );
        let accounts = crate::accounts::AccountsService::new(
            Arc::clone(&kernel),
            Arc::new(conversations.clone()),
        );
        let memory = crate::memory::MemoryService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.memory()),
            Arc::new(
                crate::agents::memory_session::AgentsRuntimeSessionPort::new(Arc::clone(
                    runtime.agents(),
                )),
            ),
            source_roots,
            generation_skills,
            Arc::new(conversations.clone()),
        );
        #[cfg(feature = "desktop-slices")]
        let web_bridge = crate::web_bridge::WebBridgeService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.web_bridge()),
            accounts.clone(),
            conversations.clone(),
        );
        let ai_orchestration = crate::ai_orchestration::AiOrchestrationService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.ai_orchestration()),
            skills.clone(),
            conversations.clone(),
            memory.clone(),
        );
        Self {
            runtime: runtime.clone(),
            db: runtime.db().clone(),
            db_path: runtime.db_path().to_path_buf(),
            agent_execution_port: runtime.agent_execution_port(),
            #[cfg(feature = "desktop-slices")]
            brand_icons,
            skills,
            accounts,
            conversation_search,
            conversations,
            memory,
            #[cfg(feature = "desktop-slices")]
            web_bridge,
            ai_orchestration,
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
    /// [`crate::AppHost::replace_execution_port`].
    pub fn with_execution_port(
        mut self,
        port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    ) -> Self {
        self.runtime.replace_execution_port(port.clone());
        self.agent_execution_port = port;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime =
            AppService::bootstrap_runtime_isolated(db_path, crate::RuntimeRole::Cli).await?;
        Ok(Self::from_runtime(&runtime))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn open_with_db_path_and_execution_port(
        db_path: PathBuf,
        agent_execution_port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    ) -> AppResult<Self> {
        let service = Self::open_with_db_path(db_path).await?;
        let runtime = crate::AppHost::for_test_with_execution_port(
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
            source_count: crate::skills::count_rows_sqlx(pool, "skill_sources")
                .await
                .map_err(AppError::external)?,
            asset_count: crate::skills::count_rows_sqlx(pool, "skills")
                .await
                .map_err(AppError::external)?,
            profile_count: crate::skills::count_rows_sqlx(pool, "skill_mount_targets")
                .await
                .map_err(AppError::external)?,
            last_scan_status: crate::skills::latest_scan_status_sqlx(pool)
                .await
                .map_err(AppError::external)?,
        })
    }

    pub fn logs_get_snapshot(
        &self,
        file_name: Option<String>,
        line_limit: Option<usize>,
    ) -> AppResult<asset_core::host::logs::LogSnapshot> {
        Ok(asset_core::host::logs::logs_get_snapshot(
            file_name, line_limit,
        )?)
    }

    pub fn logs_open_log_directory(&self) -> AppResult<()> {
        Ok(asset_core::host::logs::logs_open_log_directory()?)
    }

    pub fn logs_write_operation(
        &self,
        level: String,
        operation: String,
        message: String,
        fields: Option<BTreeMap<String, String>>,
    ) -> AppResult<()> {
        Ok(asset_core::host::logs::logs_write_operation(
            level, operation, message, fields,
        )?)
    }

    pub fn app_settings_value(&self) -> Value {
        self.runtime.app_settings_value()
    }

    pub async fn get_app_settings(
        &self,
    ) -> AppResult<asset_core::runtime::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file = if self.db.write_pool().is_err() {
            asset_core::runtime::settings_persistence::get_app_settings_readonly_with_home_sqlx(
                self.read_pool(),
                Some(&home),
            )
            .await?
        } else {
            asset_core::runtime::settings_persistence::get_app_settings_with_home_sqlx(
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
        locale: asset_core::runtime::app_settings::AppLocale,
    ) -> AppResult<asset_core::runtime::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file = asset_core::runtime::settings_persistence::initialize_app_locale_with_home_sqlx(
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
    ) -> AppResult<asset_core::db::IdleMaintenanceReport> {
        self.runtime
            .kernel()
            .run_idle_database_maintenance(Some(self.runtime.conversations().import_gate()))
            .await
            .map_err(AppError::from)
    }

    /// Structural validation of the four AI business binding slots.
    pub(crate) fn validate_ai_business_bindings(&self, settings: &Value) -> AppResult<()> {
        asset_core::contracts::settings_validation::validate_ai_business_bindings(settings)
    }

    pub async fn run_doctor(&self) -> AppResult<Value> {
        let home = self.runtime.config().home_dir.clone();
        let backup_root =
            crate::skills::skill_backup_root_with_home_sqlx(self.db.pool(), Some(&home)).await?;
        let runtime_statuses = self
            .conversations
            .list_conversation_adapter_runtime_statuses()
            .await?;
        let (runtime_status, runtime_message) =
            conversation_runtime_doctor_summary(&runtime_statuses);
        let pool = self.read_pool();
        let source_count = crate::skills::count_rows_sqlx(pool, "skill_sources")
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

pub(crate) fn conversation_runtime_doctor_summary(
    runtime_statuses: &[crate::conversations::ConversationAdapterRuntimeStatus],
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
