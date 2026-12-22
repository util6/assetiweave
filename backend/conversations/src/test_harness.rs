//! In-crate test harness assembling `ConversationsService` over an isolated
//! SQLite database so all conversation unit tests execute inside `-p conversations`
//! without depending on `asset_service` (mirrors `skills`/`accounts` test support).

#![allow(dead_code, unused_imports)]

use std::collections::HashSet;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_contracts::AgentExecutionPort;
use asset_core::application::{AppError, AppResult};
use asset_core::domain::system::ports::{MemoryReferencePort, SourceRootLookupPort};
use asset_core::domain::AppErrorView;
use asset_core::infrastructure::agent_execution::unconfigured_execution_port;
use asset_core::infrastructure::app_settings::CONVERSATION_ADAPTER_DIR_NAME;
use asset_core::infrastructure::path_utils::ensure_app_library_dirs_at;
use asset_core::infrastructure::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::infrastructure::tasks::TaskRuntime;
use asset_core::store::{
    open_migrated_database_with_hooks, open_migrated_pool_with_hooks, Database,
    DatabasePoolProfile, StoreResult,
};
use sqlx::SqlitePool;

use crate::domain::ConversationAdapterTrustState;
use crate::infra::conversations::discover_managed_conversation_adapters_at;
use crate::service::adapter_bootstrap::{
    initialize_plugin_enablements_once_on_startup, migrate_legacy_adapter_hashes,
    migrate_legacy_dev_override_packages_on_startup, seed_discovered_conversation_adapters,
};
use crate::service::conversation_pricing_calibration::ensure_pricing_ledger_calibrated_sqlx;
use crate::service::legacy_plugin_ids::{migrate_legacy_plugin_ids_on_startup, PACKAGES_DIR_NAME};
use crate::service::runtime::ConversationsRuntime;
use crate::service::ConversationsService;
use crate::store::{list_conversation_adapters_sqlx, ConversationsMigrationHook};

pub fn legacy_project_slug_prefix() -> Option<String> {
    let home = dirs::home_dir()?;
    let trimmed = home.to_string_lossy();
    let trimmed = trimmed.trim().trim_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let slug: String = trimmed
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|seg| !seg.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    (!slug.is_empty() && slug != "unspecified").then_some(slug)
}

pub async fn open_migrated_pool(db_path: &Path) -> StoreResult<SqlitePool> {
    let hook = ConversationsMigrationHook::default();
    open_migrated_pool_with_hooks(db_path, &[&hook]).await
}

pub async fn open_migrated_database(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<Database> {
    let hook = ConversationsMigrationHook::default();
    open_migrated_database_with_hooks(db_path, profile, &[&hook]).await
}

/// Test-only projection of the memory slice's `.state/projects/<slug>.json`
/// schema: conversations never depends on `memory`, so the fixture parser keeps
/// just the `source_session_id` anchors the cleanup protection logic needs.
#[derive(serde::Deserialize)]
struct TestMemoryProjectState {
    #[serde(default)]
    topic_trees: std::collections::HashMap<String, TestMemoryTopicTree>,
}

#[derive(serde::Deserialize)]
struct TestMemoryTopicTree {
    #[serde(default)]
    nodes: std::collections::HashMap<String, TestMemoryTreeNode>,
}

#[derive(serde::Deserialize)]
struct TestMemoryTreeNode {
    #[serde(default)]
    source_session_id: String,
}

struct TestMemoryReferencePort {
    kernel: Arc<KernelRuntime>,
}

#[async_trait::async_trait]
impl MemoryReferencePort for TestMemoryReferencePort {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        let dir = self
            .kernel
            .config()
            .memory_root
            .join(".state")
            .join("projects");
        if !dir.is_dir() {
            return Ok(HashSet::new());
        }
        let mut referenced = HashSet::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Ok(referenced);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(state) = serde_json::from_str::<TestMemoryProjectState>(&raw) else {
                continue;
            };
            for tree in state.topic_trees.values() {
                for node in tree.nodes.values() {
                    let sid = node.source_session_id.trim();
                    if !sid.is_empty() {
                        referenced.insert(sid.to_string());
                    }
                }
            }
        }
        Ok(referenced)
    }
}

struct TestSourceRootLookupPort;

#[async_trait::async_trait]
impl SourceRootLookupPort for TestSourceRootLookupPort {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        Ok(Vec::new())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeRole {
    ResidentHost,
    Cli,
}

pub struct TestHost {
    kernel: Arc<KernelRuntime>,
    conversations: Arc<ConversationsRuntime>,
}

impl TestHost {
    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    pub fn conversations(&self) -> &Arc<ConversationsRuntime> {
        &self.conversations
    }

    pub fn conversation_import_gate(&self) -> &tokio::sync::Mutex<()> {
        self.conversations.import_gate()
    }

    pub fn db(&self) -> &Database {
        self.kernel.db()
    }

    pub fn pool(&self) -> &SqlitePool {
        self.kernel.pool()
    }

    pub fn task_runtime(&self) -> &TaskRuntime {
        self.kernel.task_runtime()
    }

    pub fn config(&self) -> Arc<RuntimeConfig> {
        self.kernel.config()
    }

    pub fn app_settings_value(&self) -> serde_json::Value {
        self.kernel.app_settings_value()
    }

    pub async fn start_event_dispatcher(
        &self,
        consumers: Vec<Arc<dyn asset_core::infrastructure::events::DomainEventConsumer>>,
    ) -> Result<(), asset_core::infrastructure::InfraError> {
        self.kernel.start_event_dispatcher(consumers).await
    }

    pub async fn bootstrap_with_database(
        db_path: PathBuf,
        db: Database,
        builtin_conversation_adapters: Vec<crate::domain::ConversationAdapter>,
        config: Arc<RuntimeConfig>,
        initial_settings: serde_json::Value,
    ) -> asset_core::infrastructure::InfraResult<Arc<Self>> {
        let kernel = KernelRuntime::new(
            db_path,
            db,
            unconfigured_execution_port(),
            TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current()),
            config,
            initial_settings,
        );
        Ok(Arc::new(Self {
            kernel,
            conversations: ConversationsRuntime::new(builtin_conversation_adapters),
        }))
    }

    pub async fn for_test(
        db_path: PathBuf,
        db: Database,
        agent_execution_port: Arc<dyn AgentExecutionPort>,
    ) -> Arc<Self> {
        let config = Arc::new(RuntimeConfig::for_isolated_db(db_path.clone()));
        let initial_settings =
            asset_core::application::system::settings_persistence::load_or_import_app_settings_sqlx(
                db.pool(),
            )
            .await
            .unwrap_or_else(|_| serde_json::json!({}));
        let kernel = KernelRuntime::new(
            db_path,
            db,
            agent_execution_port,
            TaskRuntime::new(),
            config,
            initial_settings,
        );
        Arc::new(Self {
            kernel,
            conversations: ConversationsRuntime::new(Vec::new()),
        })
    }
}

#[derive(Clone)]
pub struct AppService {
    pub runtime: Arc<TestHost>,
    pub db: Database,
    pub db_path: PathBuf,
    inner: ConversationsService,
}

impl Deref for AppService {
    type Target = ConversationsService;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl AppService {
    pub fn from_runtime(runtime: &Arc<TestHost>) -> Self {
        let kernel = Arc::clone(runtime.kernel());
        let conversations = ConversationsService::new(
            Arc::clone(&kernel),
            Arc::clone(runtime.conversations()),
            Arc::new(TestMemoryReferencePort {
                kernel: Arc::clone(&kernel),
            }),
            Arc::new(TestSourceRootLookupPort),
        );
        Self {
            runtime: Arc::clone(runtime),
            db: kernel.db().clone(),
            db_path: kernel.db_path().to_path_buf(),
            inner: conversations,
        }
    }

    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime = bootstrap_test_host(
            db_path,
            DatabasePoolProfile::ResidentHost,
            unconfigured_execution_port(),
        )
        .await?;
        Ok(Self::from_runtime(&runtime))
    }

    pub async fn open_with_db_path_and_execution_port(
        db_path: PathBuf,
        port: Arc<dyn AgentExecutionPort>,
    ) -> AppResult<Self> {
        let runtime = bootstrap_test_host(db_path, DatabasePoolProfile::ResidentHost, port).await?;
        Ok(Self::from_runtime(&runtime))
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

    pub fn conversations(&self) -> &ConversationsService {
        &self.inner
    }

    pub async fn bootstrap_runtime_isolated(
        db_path: PathBuf,
        role: RuntimeRole,
    ) -> AppResult<Arc<TestHost>> {
        let profile = match role {
            RuntimeRole::ResidentHost => DatabasePoolProfile::ResidentHost,
            RuntimeRole::Cli => DatabasePoolProfile::Cli,
        };
        bootstrap_test_host(db_path, profile, unconfigured_execution_port()).await
    }

    pub async fn run_idle_database_maintenance(
        &self,
    ) -> AppResult<asset_core::store::IdleMaintenanceReport> {
        self.runtime
            .kernel()
            .run_idle_database_maintenance(Some(self.runtime.conversations().import_gate()))
            .await
            .map_err(AppError::from)
    }

    pub fn list_public_tasks(
        &self,
        params: asset_core::application::system::TaskListParams,
    ) -> AppResult<Vec<asset_core::application::system::TaskView>> {
        let filter = asset_core::infrastructure::tasks::TaskFilter {
            active_only: params.active_only.unwrap_or(false),
            user_visible_only: true,
            ..Default::default()
        };
        Ok(self
            .runtime
            .task_runtime()
            .list(filter)
            .into_iter()
            .map(|snapshot| asset_core::application::system::TaskView::from_snapshot(&snapshot))
            .collect())
    }

    pub fn task_runtime(&self) -> &TaskRuntime {
        self.runtime.task_runtime()
    }

    pub async fn save_app_settings(
        &self,
        patch: serde_json::Value,
    ) -> AppResult<asset_core::infrastructure::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        let file =
            asset_core::application::system::settings_persistence::save_app_settings_with_home_sqlx(
                self.db.pool(),
                patch,
                Some(&home),
            )
            .await?;
        self.runtime
            .kernel()
            .update_app_settings_value(file.settings.clone());
        Ok(file)
    }

    pub async fn get_app_settings(
        &self,
    ) -> AppResult<asset_core::infrastructure::app_settings::AppSettingsFile> {
        let home = self.runtime.config().home_dir.clone();
        Ok(
            asset_core::application::system::settings_persistence::get_app_settings_with_home_sqlx(
                self.db.pool(),
                Some(&home),
            )
            .await?,
        )
    }

    pub async fn state_revisions(
        &self,
    ) -> AppResult<asset_core::application::system::state_revisions::StateRevisionsView> {
        let map = asset_core::store::load_state_revisions_sqlx(self.read_pool())
            .await
            .map_err(AppError::Store)?;
        let revisions = map
            .entries()
            .map(|(domain, value)| (domain.as_str().to_string(), value))
            .collect();
        Ok(asset_core::application::system::state_revisions::StateRevisionsView { revisions })
    }

    pub async fn execute_task<T, F, Fut>(
        &self,
        spec: asset_core::infrastructure::tasks::TaskSpec,
        task: F,
    ) -> AppResult<asset_core::infrastructure::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(asset_core::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = asset_core::infrastructure::tasks::InfraResult<
                    asset_core::infrastructure::tasks::TaskOutput<T>,
                >,
            > + Send
            + 'static,
    {
        Ok(self.runtime.kernel().execute_task(spec, task).await?)
    }
}

async fn bootstrap_test_host(
    db_path: PathBuf,
    profile: DatabasePoolProfile,
    port: Arc<dyn AgentExecutionPort>,
) -> AppResult<Arc<TestHost>> {
    if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(AppError::external)?;
    }
    let config = Arc::new(RuntimeConfig::for_isolated_db(db_path.clone()));
    let managed_root = config.home_dir.join(CONVERSATION_ADAPTER_DIR_NAME);
    let hook = ConversationsMigrationHook::default();
    let db = open_migrated_database_with_hooks(&db_path, profile, &[&hook]).await?;
    let pool = db.write_pool()?.clone();
    ensure_app_library_dirs_at(&config.home_dir)?;
    migrate_legacy_plugin_ids_on_startup(
        &pool,
        &config.home_dir,
        &managed_root.join(PACKAGES_DIR_NAME),
    )
    .await;
    let initial_settings =
        asset_core::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
            &pool,
            Some(&config.home_dir),
        )
        .await
        .unwrap_or_else(|_| serde_json::json!({}));
    migrate_legacy_dev_override_packages_on_startup(&pool).await;
    let managed_adapters =
        discover_managed_conversation_adapters_at(&managed_root).unwrap_or_default();
    seed_discovered_conversation_adapters(&pool, &managed_adapters).await?;
    initialize_plugin_enablements_once_on_startup(&pool, &config.home_dir).await;
    let _ = ensure_pricing_ledger_calibrated_sqlx(&pool).await;
    migrate_legacy_adapter_hashes(&pool).await?;

    let builtin_adapters = list_conversation_adapters_sqlx(db.read_pool())
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|adapter| adapter.trust_state == ConversationAdapterTrustState::BuiltIn)
        .collect();
    let kernel = KernelRuntime::new(
        db_path,
        db,
        port,
        TaskRuntime::new(),
        config,
        initial_settings,
    );
    Ok(Arc::new(TestHost {
        kernel,
        conversations: ConversationsRuntime::new(builtin_adapters),
    }))
}

impl AppService {
    /// 测试夹具写入 memory 切片的 `.state/projects/<slug>.json` 最小锚点文件。
    pub fn write_test_memory_project_state(
        &self,
        slug: &str,
        source_session_id: &str,
    ) -> std::io::Result<PathBuf> {
        let path = self.memory_state_project_file(slug);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let node_id = format!(
            "{}#T0",
            crate::domain::conversation_id_fragment(source_session_id)
        );
        let state = serde_json::json!({
            "project_slug": slug,
            "topic_trees": {
                "topic-1": {
                    "topic_id": "topic-1",
                    "topic_name": "Demo topic",
                    "root_node_ids": [node_id],
                    "nodes": {
                        node_id.clone(): {
                            "id": node_id,
                            "parent_id": null,
                            "topic_id": "topic-1",
                            "summary": "remembered ping",
                            "status": "completed",
                            "source_session_id": source_session_id,
                            "turn_index": 0,
                            "created_at": "2026-01-01T00:00:00Z",
                            "updated_at": "2026-01-01T00:00:00Z"
                        }
                    }
                }
            },
            "session_watermarks": {},
            "updated_at": "2026-01-01T00:00:00Z"
        });
        std::fs::write(&path, serde_json::to_string_pretty(&state)?)?;
        Ok(path)
    }

    pub fn write_test_memory_markdown(
        &self,
        rel_path: &str,
        content: &str,
    ) -> std::io::Result<PathBuf> {
        let path = self.runtime.config().memory_root.join(rel_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
        Ok(path)
    }

    pub fn memory_state_project_file(&self, slug: &str) -> PathBuf {
        self.runtime
            .config()
            .memory_root
            .join(".state")
            .join("projects")
            .join(format!("{slug}.json"))
    }

    pub fn memory_projects_dir(&self) -> PathBuf {
        self.runtime.config().memory_root.join("projects")
    }
}
