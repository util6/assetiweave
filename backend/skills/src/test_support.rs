//! In-crate test support assembling the skills slice service over an isolated
//! SQLite database, mirroring the production `AppService` bootstrap used by the
//! skill tests before T09.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use asset_core::application::{AppError, AppResult, StateRevisionsView};
use asset_core::infrastructure::runtime::KernelRuntime;
use asset_core::infrastructure::tasks::TaskRuntime;
use asset_core::store::{Database, DatabasePoolProfile};

use crate::infra::target_catalog::TargetCatalog;
use crate::service::catalog::service::SkillsService;
use crate::service::defaults::seed_skill_defaults_with_catalog;
use crate::service::generation_skill::MEMORY_GENERATION_SKILL_ID;
use crate::service::runtime::SkillsRuntime;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeRole {
    ResidentHost,
    Cli,
}

pub struct TestRuntime {
    kernel: Arc<KernelRuntime>,
    skills: Arc<SkillsRuntime>,
}

impl TestRuntime {
    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        &self.kernel
    }

    pub fn skills(&self) -> &Arc<SkillsRuntime> {
        &self.skills
    }

    pub fn task_runtime(&self) -> &TaskRuntime {
        self.kernel.task_runtime()
    }

    pub fn target_catalog(&self) -> Arc<TargetCatalog> {
        self.skills.target_catalog()
    }
}

#[allow(dead_code)]
pub struct AppService {
    pub db: Database,
    pub db_path: PathBuf,
    pub kernel: Arc<KernelRuntime>,
    pub runtime: Arc<TestRuntime>,
    inner: SkillsService,
}

impl Deref for AppService {
    type Target = SkillsService;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

async fn bootstrap_host(db_path: PathBuf) -> AppResult<Arc<TestRuntime>> {
    let config = Arc::new(
        asset_core::infrastructure::runtime::RuntimeConfig::for_isolated_db(db_path.clone()),
    );
    asset_core::infrastructure::path_utils::ensure_app_library_dirs_at(&config.home_dir)?;
    let db = asset_core::store::open_migrated_database(&db_path, DatabasePoolProfile::Cli).await?;
    let pool = db.pool().clone();
    let _ = asset_core::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
        &pool,
        Some(&config.home_dir),
    )
    .await?;
    let catalog = TargetCatalog::builtin_for_tests()?;
    seed_skill_defaults_with_catalog(&pool, &catalog).await?;
    let initial_settings =
        asset_core::application::system::settings_persistence::load_or_import_app_settings_sqlx(
            &pool,
        )
        .await
        .unwrap_or_else(|_| serde_json::json!({}));
    let kernel = KernelRuntime::new(
        db_path,
        db,
        asset_core::infrastructure::agent_execution::unconfigured_execution_port(),
        TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current()),
        config,
        initial_settings,
    );
    let skills = SkillsRuntime::new(
        kernel
            .db_path()
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("target-providers"),
        catalog,
    );
    Ok(Arc::new(TestRuntime { kernel, skills }))
}

impl AppService {
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let runtime = bootstrap_host(db_path).await?;
        Ok(Self::from_runtime(&runtime))
    }

    pub async fn bootstrap_runtime_isolated(
        db_path: PathBuf,
        _role: RuntimeRole,
    ) -> AppResult<Arc<TestRuntime>> {
        bootstrap_host(db_path).await
    }

    pub fn from_runtime(runtime: &Arc<TestRuntime>) -> Self {
        let kernel = Arc::clone(runtime.kernel());
        let skills_runtime = Arc::clone(runtime.skills());
        let inner = SkillsService::new(Arc::clone(&kernel), skills_runtime);
        Self {
            db: kernel.db().clone(),
            db_path: kernel.db_path().to_path_buf(),
            kernel,
            runtime: Arc::clone(runtime),
            inner,
        }
    }

    pub async fn state_revisions(&self) -> AppResult<StateRevisionsView> {
        let snapshot = asset_core::store::load_state_revisions_sqlx(self.db.pool()).await?;
        Ok(StateRevisionsView {
            revisions: snapshot
                .entries()
                .map(|(domain, revision)| (domain.as_str().to_string(), revision))
                .collect(),
        })
    }

    pub async fn validate_memory_settings(
        &self,
        settings_val: &serde_json::Value,
    ) -> AppResult<()> {
        let Some(memory_val) = settings_val.get("memory") else {
            return Ok(());
        };
        if let Ok(memory_settings) = serde_json::from_value::<
            asset_core::infrastructure::app_settings::MemorySettings,
        >(memory_val.clone())
        {
            memory_settings.validate_schedule()?;
            if let Some(ref asset_id) = memory_settings.generation_skill_asset_id {
                let trimmed = asset_id.trim();
                if !trimmed.is_empty() && trimmed != MEMORY_GENERATION_SKILL_ID {
                    self.inner.validate_generation_skill_asset(trimmed).await?;
                }
            }
        }
        Ok(())
    }
}

/// Create a fresh migrated SQLite pool for isolated store tests.
pub async fn create_test_pool() -> sqlx::SqlitePool {
    let dir =
        std::env::temp_dir().join(format!("assetiweave-skills-store-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    asset_core::store::open_migrated_pool(&dir.join("app.db"))
        .await
        .expect("open migrated pool")
}

#[allow(dead_code)]
pub fn error_label(error: &AppError) -> String {
    error.to_string()
}
