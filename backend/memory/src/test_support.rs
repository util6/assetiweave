//! In-crate test support assembling `MemoryService` over an isolated SQLite
//! database, mirroring the production `AppService` bootstrap used by the memory
//! tests before T12 and without depending on the `asset_service` composition root.

#![allow(dead_code, unused_imports)]

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use agent_contracts::AgentExecutionPort;
use asset_core::contracts::agents::{noop_memory_agent_session_port, MemoryAgentSessionPort};
use asset_core::contracts::execution::unconfigured_execution_port;
use asset_core::contracts::generation_skill::GenerationSkillLibraryPort;
use asset_core::contracts::ports::SourceRootLookupPort;
use asset_core::contracts::AppErrorView;
use asset_core::contracts::{AppError, AppResult};
use asset_core::db::{open_migrated_database_with_hooks, Database, DatabasePoolProfile};
use asset_core::host::path_utils::ensure_app_library_dirs_at;
use asset_core::runtime::app_settings::AppSettingsFile;
use asset_core::runtime::settings_persistence::{
    load_or_import_app_settings_sqlx, load_or_import_app_settings_with_home_sqlx,
    save_app_settings_with_revision_and_home_sqlx,
};
use asset_core::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::tasks::TaskRuntime;
use conversations::{ConversationsMigrationHook, ConversationsRuntime, ConversationsService};
use sqlx::SqlitePool;

use crate::runtime::MemoryRuntime;
use crate::service::{MemoryReferenceStore, MemoryService};

struct TestSourceRootLookupPort {
    kernel: Arc<KernelRuntime>,
}

#[async_trait::async_trait]
impl SourceRootLookupPort for TestSourceRootLookupPort {
    /// Mirrors the production skills-owned lookup: `skill_sources.repo_root`
    /// ordered by priority/name, so project-directory resolution tests keep
    /// their registered-root expectations without depending on `skills`.
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        let roots = sqlx::query_scalar::<_, Option<String>>(
            "SELECT repo_root FROM skill_sources ORDER BY priority ASC, name ASC",
        )
        .fetch_all(self.kernel.pool())
        .await
        .map_err(|error| AppError::from(asset_core::db::StoreError::external(error)).view())?;
        Ok(roots.into_iter().flatten().collect())
    }
}

struct TestGenerationSkillLibraryPort;

#[async_trait::async_trait]
impl GenerationSkillLibraryPort for TestGenerationSkillLibraryPort {
    fn generation_system_skill_root(&self) -> AppResult<PathBuf> {
        Ok(std::env::temp_dir())
    }

    async fn generation_skill_backup_root(&self) -> AppResult<PathBuf> {
        Ok(std::env::temp_dir())
    }

    async fn refresh_generation_skill_sources(&self) -> AppResult<()> {
        Ok(())
    }

    async fn validate_generation_skill_asset_id(&self, _asset_id: &str) -> AppResult<()> {
        Ok(())
    }
}

pub struct TestRuntime {
    kernel: Arc<KernelRuntime>,
    memory: Arc<MemoryRuntime>,
    agent_sessions: Arc<dyn MemoryAgentSessionPort>,
    conversations: Arc<ConversationsRuntime>,
}

impl TestRuntime {
    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    pub fn config(&self) -> Arc<RuntimeConfig> {
        self.kernel.config()
    }

    pub fn task_runtime(&self) -> &TaskRuntime {
        self.kernel.task_runtime()
    }

    pub fn memory(&self) -> &Arc<MemoryRuntime> {
        &self.memory
    }

    pub fn agent_sessions(&self) -> &Arc<dyn MemoryAgentSessionPort> {
        &self.agent_sessions
    }

    pub fn conversations(&self) -> &Arc<ConversationsRuntime> {
        &self.conversations
    }
}

/// Minimal in-crate test composition root: same runtime boundary as production
/// `AppService`, exposing the memory slice service through `Deref`.
pub struct AppService {
    pub runtime: Arc<TestRuntime>,
    pub db: Database,
    pub db_path: PathBuf,
    inner: MemoryService,
}

impl Deref for AppService {
    type Target = MemoryService;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

async fn bootstrap_host(
    db_path: PathBuf,
    agent_execution_port: Arc<dyn AgentExecutionPort>,
) -> AppResult<Arc<TestRuntime>> {
    let config = Arc::new(RuntimeConfig::for_isolated_db(db_path.clone()));
    ensure_app_library_dirs_at(&config.home_dir)?;
    let migration_hook = ConversationsMigrationHook::new();
    let db = open_migrated_database_with_hooks(
        &db_path,
        DatabasePoolProfile::ResidentHost,
        &[&migration_hook],
    )
    .await?;
    let pool = db.pool().clone();
    let _ = load_or_import_app_settings_with_home_sqlx(&pool, Some(&config.home_dir)).await?;
    let initial_settings = load_or_import_app_settings_sqlx(&pool)
        .await
        .unwrap_or_else(|_| serde_json::json!({}));
    let kernel = KernelRuntime::new(
        db_path,
        db,
        agent_execution_port,
        TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current()),
        config,
        initial_settings,
    );
    Ok(Arc::new(TestRuntime {
        kernel,
        memory: MemoryRuntime::new(),
        agent_sessions: noop_memory_agent_session_port(),
        conversations: ConversationsRuntime::new(Vec::new()),
    }))
}

impl AppService {
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime = bootstrap_host(db_path, unconfigured_execution_port()).await?;
        Ok(Self::from_runtime(&runtime))
    }

    pub async fn open_with_db_path_and_execution_port(
        db_path: PathBuf,
        agent_execution_port: Arc<dyn AgentExecutionPort>,
    ) -> AppResult<Self> {
        let runtime = bootstrap_host(db_path, agent_execution_port).await?;
        Ok(Self::from_runtime(&runtime))
    }

    pub fn from_runtime(runtime: &Arc<TestRuntime>) -> Self {
        let kernel = Arc::clone(runtime.kernel());
        let source_roots: Arc<dyn SourceRootLookupPort> = Arc::new(TestSourceRootLookupPort {
            kernel: Arc::clone(&kernel),
        });
        let generation_skills: Arc<dyn GenerationSkillLibraryPort> =
            Arc::new(TestGenerationSkillLibraryPort);
        let memory_references = Arc::new(MemoryReferenceStore::new(Arc::clone(&kernel)));
        let conversations = ConversationsService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.conversations()),
            memory_references,
            Arc::clone(&source_roots),
            Arc::new(asset_core::contracts::NoopConversationSearchPort),
            Arc::new(asset_core::contracts::NoopTrackedSkillCatalogPort),
        );
        let inner = MemoryService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.memory()),
            Arc::clone(runtime.agent_sessions()),
            source_roots,
            generation_skills,
            Arc::new(conversations),
        );
        Self {
            db: kernel.db().clone(),
            db_path: kernel.db_path().to_path_buf(),
            runtime: Arc::clone(runtime),
            inner,
        }
    }

    pub fn memory(&self) -> &MemoryService {
        &self.inner
    }

    pub fn pool(&self) -> &SqlitePool {
        self.db.pool()
    }

    pub fn read_pool(&self) -> &SqlitePool {
        self.db.read_pool()
    }

    pub fn write_pool(&self) -> AppResult<&SqlitePool> {
        self.db.write_pool().map_err(AppError::from)
    }

    pub async fn save_app_settings(
        &self,
        settings: serde_json::Value,
    ) -> AppResult<AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file =
            save_app_settings_with_revision_and_home_sqlx(self.db.pool(), settings, Some(&home))
                .await?;
        self.runtime
            .kernel()
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }
}
