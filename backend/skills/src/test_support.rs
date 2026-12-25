//! In-crate test support assembling the skills slice service over an isolated
//! SQLite database, mirroring the production `AppService` bootstrap used by the
//! skill tests before T09.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::Arc;

use asset_core::contracts::{AppError, AppResult, StateRevisionsView};
use asset_core::db::{Database, DatabasePoolProfile};
use asset_core::runtime::KernelRuntime;
use asset_core::tasks::TaskRuntime;

use crate::defaults::defaults::seed_skill_defaults_with_catalog;
use crate::runtime::SkillsRuntime;
use crate::service::SkillsService;
use crate::target_catalog::TargetCatalog;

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
    let config = Arc::new(asset_core::runtime::RuntimeConfig::for_isolated_db(
        db_path.clone(),
    ));
    asset_core::host::path_utils::ensure_app_library_dirs_at(&config.home_dir)?;
    let db = asset_core::db::open_migrated_database(&db_path, DatabasePoolProfile::Cli).await?;
    let pool = db.pool().clone();
    let _ = asset_core::runtime::settings_persistence::load_or_import_app_settings_with_home_sqlx(
        &pool,
        Some(&config.home_dir),
    )
    .await?;
    let catalog = TargetCatalog::builtin_for_tests()?;
    seed_skill_defaults_with_catalog(&pool, &catalog).await?;
    let initial_settings =
        asset_core::runtime::settings_persistence::load_or_import_app_settings_sqlx(&pool)
            .await
            .unwrap_or_else(|_| serde_json::json!({}));
    let kernel = KernelRuntime::new(
        db_path,
        db,
        asset_core::contracts::execution::unconfigured_execution_port(),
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
        let inner = SkillsService::new(
            Arc::clone(&kernel),
            skills_runtime,
            Arc::new(asset_core::contracts::skill_invocation_ports::NoopSkillInvocationStatsPort),
        );
        Self {
            db: kernel.db().clone(),
            db_path: kernel.db_path().to_path_buf(),
            kernel,
            runtime: Arc::clone(runtime),
            inner,
        }
    }

    pub async fn state_revisions(&self) -> AppResult<StateRevisionsView> {
        let snapshot = asset_core::db::load_state_revisions_sqlx(self.db.pool()).await?;
        Ok(StateRevisionsView {
            revisions: snapshot
                .entries()
                .map(|(domain, revision)| (domain.as_str().to_string(), revision))
                .collect(),
        })
    }
}

/// Create a fresh migrated SQLite pool for isolated store tests.
pub async fn create_test_pool() -> sqlx::SqlitePool {
    let dir =
        std::env::temp_dir().join(format!("assetiweave-skills-store-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    asset_core::db::open_migrated_pool(&dir.join("app.db"))
        .await
        .expect("open migrated pool")
}

#[allow(dead_code)]
pub fn error_label(error: &AppError) -> String {
    error.to_string()
}
