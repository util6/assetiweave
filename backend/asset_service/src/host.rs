use crate::ai_orchestration::AiOrchestrationRuntime;
use crate::conversations::{ConversationAdapter, ConversationSearchResult, ConversationsRuntime};
use crate::memory::MemoryRuntime;
use crate::skills::{SkillsRuntime, TargetCatalog};
use agent_contracts::AgentExecutionPort;
use agent_engine::infrastructure::agents_runtime::AgentsRuntime;
use agent_engine::infrastructure::session_streams;
use asset_core::contracts::execution::unconfigured_execution_port;
use asset_core::runtime::KernelRuntime;
use asset_core::{
    contracts::infra_error::{InfraError, InfraResult},
    db::Database,
    tasks::TaskRuntime,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

#[cfg(feature = "desktop-slices")]
use crate::web_bridge::{WebBridgeRuntime, WebBridgeState};

#[cfg(any(test, feature = "test-support"))]
use crate::conversations::ConversationAdapterTrustState;

/// Process role of a bootstrapped runtime.
///
/// `Cli` is deliberately **not** named after the AI single-turn execution mode: this enum
/// describes which *process* owns the runtime, and the AI one-shot mode lives in
/// [`agent_contracts::AgentExecutionMode::OneShot`]. The two used to share a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeRole {
    ResidentHost,
    Cli,
}

/// 强类型宿主运行时容器：持有零业务 `KernelRuntime` 与 6 个业务切片 `*Runtime`。
pub struct AppHost {
    kernel: Arc<KernelRuntime>,
    skills: Arc<SkillsRuntime>,
    conversations: Arc<ConversationsRuntime>,
    memory: Arc<MemoryRuntime>,
    #[cfg(feature = "desktop-slices")]
    web_bridge: Arc<WebBridgeRuntime>,
    agents: Arc<AgentsRuntime>,
    ai_orchestration: Arc<AiOrchestrationRuntime>,
}

static PROCESS_RUNTIME: OnceLock<Arc<AppHost>> = OnceLock::new();

impl AppHost {
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        kernel: Arc<KernelRuntime>,
        skills: Arc<SkillsRuntime>,
        conversations: Arc<ConversationsRuntime>,
        memory: Arc<MemoryRuntime>,
        #[cfg(feature = "desktop-slices")] web_bridge: Arc<WebBridgeRuntime>,
        agents: Arc<AgentsRuntime>,
        ai_orchestration: Arc<AiOrchestrationRuntime>,
    ) -> Arc<Self> {
        Arc::new(Self {
            kernel,
            skills,
            conversations,
            memory,
            #[cfg(feature = "desktop-slices")]
            web_bridge,
            agents,
            ai_orchestration,
        })
    }

    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    pub fn skills(&self) -> &Arc<SkillsRuntime> {
        &self.skills
    }

    pub fn conversations(&self) -> &Arc<ConversationsRuntime> {
        &self.conversations
    }

    pub fn memory(&self) -> &Arc<MemoryRuntime> {
        &self.memory
    }

    #[cfg(feature = "desktop-slices")]
    pub fn web_bridge(&self) -> &Arc<WebBridgeRuntime> {
        &self.web_bridge
    }

    pub fn agents(&self) -> &Arc<AgentsRuntime> {
        &self.agents
    }

    pub fn ai_orchestration(&self) -> &Arc<AiOrchestrationRuntime> {
        &self.ai_orchestration
    }

    pub async fn bootstrap(
        db_path: PathBuf,
        pool: sqlx::SqlitePool,
        target_catalog_dir: PathBuf,
        target_catalog: TargetCatalog,
        builtin_conversation_adapters: Vec<ConversationAdapter>,
        initial_settings: serde_json::Value,
    ) -> InfraResult<Arc<Self>> {
        let config = Arc::new(
            asset_core::runtime::config::RuntimeConfig::from_environment_or_isolated(&db_path)?,
        );
        Self::bootstrap_with_config(
            db_path,
            pool,
            target_catalog_dir,
            target_catalog,
            builtin_conversation_adapters,
            config,
            initial_settings,
        )
        .await
    }

    pub async fn bootstrap_with_config(
        db_path: PathBuf,
        pool: sqlx::SqlitePool,
        target_catalog_dir: PathBuf,
        target_catalog: TargetCatalog,
        builtin_conversation_adapters: Vec<ConversationAdapter>,
        config: Arc<asset_core::runtime::config::RuntimeConfig>,
        initial_settings: serde_json::Value,
    ) -> InfraResult<Arc<Self>> {
        Self::bootstrap_with_database(
            db_path,
            Database::from_pool(pool),
            target_catalog_dir,
            target_catalog,
            builtin_conversation_adapters,
            config,
            initial_settings,
        )
        .await
    }

    /// Pure read-only runtime bootstrap: performs zero database or filesystem writes.
    pub async fn bootstrap_readonly_with_database(
        db_path: PathBuf,
        db: Database,
        target_catalog_dir: PathBuf,
        target_catalog: TargetCatalog,
        config: Arc<asset_core::runtime::config::RuntimeConfig>,
        initial_settings: serde_json::Value,
    ) -> InfraResult<Arc<Self>> {
        Self::bootstrap_with_database(
            db_path,
            db,
            target_catalog_dir,
            target_catalog,
            Vec::new(),
            config,
            initial_settings,
        )
        .await
    }

    pub async fn bootstrap_with_database(
        db_path: PathBuf,
        db: Database,
        target_catalog_dir: PathBuf,
        target_catalog: TargetCatalog,
        builtin_conversation_adapters: Vec<ConversationAdapter>,
        config: Arc<asset_core::runtime::config::RuntimeConfig>,
        initial_settings: serde_json::Value,
    ) -> InfraResult<Arc<Self>> {
        let task_runtime = TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current());
        let kernel = KernelRuntime::new(
            db_path,
            db,
            unconfigured_execution_port(),
            task_runtime,
            config,
            initial_settings,
        );
        Ok(Self::from_parts(
            kernel,
            SkillsRuntime::new(target_catalog_dir, target_catalog),
            ConversationsRuntime::new(builtin_conversation_adapters),
            MemoryRuntime::new(),
            #[cfg(feature = "desktop-slices")]
            WebBridgeRuntime::new(),
            AgentsRuntime::new(),
            AiOrchestrationRuntime::new(),
        ))
    }

    /// Test-only runtime builder. Tests still construct the same resident
    /// runtime boundary as production, but inject their temporary database and
    /// execution port instead of reopening a second application service path.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn for_test(
        db_path: PathBuf,
        db: Database,
        agent_execution_port: Arc<dyn AgentExecutionPort>,
    ) -> Arc<Self> {
        Self::for_test_with_target_catalog(
            db_path,
            db,
            agent_execution_port,
            TargetCatalog::builtin().expect("test target catalog must be valid"),
        )
        .await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn for_test_with_target_catalog(
        db_path: PathBuf,
        db: Database,
        agent_execution_port: Arc<dyn AgentExecutionPort>,
        target_catalog: TargetCatalog,
    ) -> Arc<Self> {
        let target_catalog_dir = db_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("target-providers");
        let adapters = crate::conversations::list_conversation_adapters_sqlx(db.pool())
            .await
            .unwrap_or_default();
        let builtin_conversation_adapters = adapters
            .iter()
            .filter(|adapter| adapter.trust_state == ConversationAdapterTrustState::BuiltIn)
            .cloned()
            .collect();
        let initial_settings =
            asset_core::runtime::settings_persistence::load_or_import_app_settings_sqlx(db.pool())
                .await
                .unwrap_or_else(|_| {
                    asset_core::runtime::app_settings::canonicalize_settings(serde_json::json!({}))
                        .unwrap_or_else(|_| serde_json::json!({}))
                });
        let config = Arc::new(asset_core::runtime::config::RuntimeConfig::for_isolated_db(
            db_path.clone(),
        ));
        let kernel = KernelRuntime::new(
            db_path,
            db,
            agent_execution_port,
            TaskRuntime::new(),
            config,
            initial_settings,
        );
        Self::from_parts(
            kernel,
            SkillsRuntime::new(target_catalog_dir, target_catalog),
            ConversationsRuntime::new(builtin_conversation_adapters),
            MemoryRuntime::new(),
            #[cfg(feature = "desktop-slices")]
            WebBridgeRuntime::new(),
            AgentsRuntime::new(),
            AiOrchestrationRuntime::new(),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn for_test_with_execution_port(
        db_path: PathBuf,
        db: Database,
        agent_execution_port: Arc<dyn AgentExecutionPort>,
    ) -> Arc<Self> {
        Self::for_test(db_path, db, agent_execution_port).await
    }

    pub fn config(&self) -> Arc<asset_core::runtime::config::RuntimeConfig> {
        self.kernel.config()
    }

    pub async fn start_resident_services(self: &Arc<Self>) {
        self.kernel.start_resident_services().await;
    }

    pub async fn start_event_dispatcher(
        &self,
        consumers: Vec<Arc<dyn asset_core::events::DomainEventConsumer>>,
    ) -> Result<(), InfraError> {
        self.kernel.start_event_dispatcher(consumers).await
    }

    pub fn db(&self) -> &Database {
        self.kernel.db()
    }

    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.kernel.pool()
    }

    pub fn read_pool(&self) -> &sqlx::SqlitePool {
        self.kernel.read_pool()
    }

    pub fn write_pool(&self) -> asset_core::db::StoreResult<&sqlx::SqlitePool> {
        self.kernel.write_pool()
    }

    pub fn db_path(&self) -> &Path {
        self.kernel.db_path()
    }

    pub fn conversation_import_gate(&self) -> &tokio::sync::Mutex<()> {
        self.conversations.import_gate()
    }

    pub fn app_settings_value(&self) -> serde_json::Value {
        self.kernel.app_settings_value()
    }

    pub fn update_app_settings_value(&self, new_settings: serde_json::Value) {
        self.kernel.update_app_settings_value(new_settings);
    }

    pub fn backend_settings(
        &self,
    ) -> InfraResult<asset_core::runtime::app_settings::BackendSettings> {
        self.kernel.backend_settings()
    }

    pub fn agent_execution_port(&self) -> Arc<dyn AgentExecutionPort> {
        self.kernel.agent_execution_port()
    }

    /// Replaces the execution port bound in the runtime.
    pub fn replace_execution_port(&self, port: Arc<dyn AgentExecutionPort>) {
        self.kernel.replace_execution_port(port);
    }

    pub fn task_runtime(&self) -> &TaskRuntime {
        self.kernel.task_runtime()
    }

    pub fn session_streams(&self) -> &session_streams::SessionStreamRegistry {
        self.agents.session_streams()
    }

    /// 本地网页桥接的进程内运行态（#410）。
    #[cfg(feature = "desktop-slices")]
    pub fn web_bridge_state(&self) -> Arc<WebBridgeState> {
        self.web_bridge.state()
    }

    pub fn store_conversation_search_result(
        &self,
        task_id: impl Into<String>,
        result: ConversationSearchResult,
    ) {
        self.conversations.store_search_result(task_id, result);
    }

    pub fn get_conversation_search_result(
        &self,
        task_id: &str,
    ) -> Option<ConversationSearchResult> {
        self.conversations.get_search_result(task_id)
    }

    pub fn target_catalog(&self) -> Arc<TargetCatalog> {
        self.skills.target_catalog()
    }

    pub fn target_catalog_dir(&self) -> &Path {
        self.skills.target_catalog_dir()
    }

    /// Publish an already validated and reconciled catalog snapshot.
    pub fn publish_target_catalog(&self, catalog: TargetCatalog) -> Arc<TargetCatalog> {
        self.skills.publish_target_catalog(catalog)
    }

    pub fn builtin_conversation_adapters(&self) -> Arc<Vec<ConversationAdapter>> {
        self.conversations.builtin_adapters()
    }

    pub fn is_shutting_down(&self) -> bool {
        self.kernel.is_shutting_down()
    }

    pub fn has_event_dispatcher(&self) -> bool {
        self.kernel.has_event_dispatcher()
    }

    pub fn notify_domain_events(&self) {
        self.kernel.notify_domain_events();
    }
}

pub fn install_process_runtime(runtime: Arc<AppHost>) -> InfraResult<()> {
    PROCESS_RUNTIME
        .set(runtime.clone())
        .map_err(|_| InfraError::Conflict("进程运行时已经初始化".to_string()))?;
    asset_core::runtime::config::install_process_runtime_config(runtime.config());
    Ok(())
}

pub fn current_process_runtime() -> Option<Arc<AppHost>> {
    PROCESS_RUNTIME.get().cloned()
}
