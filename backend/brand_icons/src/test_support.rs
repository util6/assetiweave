//! In-crate test support assembling the slice service over an isolated SQLite
//! database, mirroring the production `AppService::open_with_db_path` bootstrap
//! used by the icon tests before T08.

use std::path::PathBuf;
use std::sync::Arc;

use asset_core::application::StateRevisionsView;
use asset_core::application::{AppError, AppResult};
use asset_core::domain::AppShortcut;
use asset_core::infrastructure::runtime::KernelRuntime;
use asset_core::infrastructure::tasks::{TaskHandle, TaskRuntime};
use asset_core::store::Database;

use crate::{AcpMarketIconCandidate, BrandIconRegistryView, BrandIconsService};

pub struct TestRuntime {
    kernel: Arc<KernelRuntime>,
}

impl TestRuntime {
    pub fn task_runtime(&self) -> &TaskRuntime {
        self.kernel.task_runtime()
    }
}

pub struct AppService {
    pub db: Database,
    pub runtime: TestRuntime,
    inner: BrandIconsService,
}

impl AppService {
    pub async fn open_with_db_path(db_path: PathBuf) -> AppResult<Self> {
        let config = Arc::new(
            asset_core::infrastructure::runtime::RuntimeConfig::for_isolated_db(db_path.clone()),
        );
        asset_core::infrastructure::path_utils::ensure_app_library_dirs_at(&config.home_dir)?;
        let db = asset_core::store::open_migrated_database(
            &db_path,
            asset_core::store::DatabasePoolProfile::Cli,
        )
        .await?;
        let pool = db.pool().clone();
        let _ = asset_core::application::system::settings_persistence::load_or_import_app_settings_with_home_sqlx(
            &pool,
            Some(&config.home_dir),
        )
        .await?;
        let catalog = asset_core::infrastructure::target_catalog::TargetCatalog::builtin_for_tests()?;
        asset_core::application::system::defaults::seed_defaults_with_catalog(&pool, &catalog)
            .await?;
        crate::seed_builtin_brand_icons_on_startup(&pool).await?;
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
        let inner = BrandIconsService::new(Arc::clone(&kernel));
        Ok(Self {
            db: kernel.db().clone(),
            runtime: TestRuntime { kernel },
            inner,
        })
    }

    pub async fn list_brand_icons(&self) -> AppResult<BrandIconRegistryView> {
        self.inner.list_brand_icons().await
    }

    pub async fn set_brand_icon_override(
        &self,
        params: crate::SetBrandIconOverrideParams,
    ) -> AppResult<BrandIconRegistryView> {
        self.inner.set_brand_icon_override(params).await
    }

    pub async fn reset_brand_icon_override(&self, brand_key: &str) -> AppResult<BrandIconRegistryView> {
        self.inner.reset_brand_icon_override(brand_key).await
    }

    pub async fn cache_acp_market_icons(
        &self,
        candidates: &[AcpMarketIconCandidate],
        allowed_prefixes: &[String],
    ) -> AppResult<usize> {
        self.inner
            .cache_acp_market_icons(candidates, allowed_prefixes)
            .await
    }

    pub async fn spawn_acp_market_icon_cache_if_needed(
        &self,
        candidates: Vec<AcpMarketIconCandidate>,
        allowed_prefixes: Vec<String>,
    ) -> AppResult<bool> {
        self.inner
            .spawn_acp_market_icon_cache_if_needed(candidates, allowed_prefixes)
            .await
    }

    pub async fn get_icon_registry_settings_with_env(
        &self,
        env_source: Option<&str>,
    ) -> AppResult<crate::IconRegistrySourceView> {
        self.inner
            .get_icon_registry_settings_with_env(env_source)
            .await
    }

    pub async fn set_icon_registry_source_with_env(
        &self,
        source: &str,
        env_source: Option<&str>,
    ) -> AppResult<crate::IconRegistrySourceView> {
        self.inner
            .set_icon_registry_source_with_env(source, env_source)
            .await
    }

    pub async fn reset_icon_registry_source_with_env(
        &self,
        env_source: Option<&str>,
    ) -> AppResult<crate::IconRegistrySourceView> {
        self.inner
            .reset_icon_registry_source_with_env(env_source)
            .await
    }

    pub fn spawn_sync_icon_registry_task(
        &self,
        env_source: Option<String>,
    ) -> AppResult<TaskHandle<serde_json::Value>> {
        self.inner.spawn_sync_icon_registry_task(env_source)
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

    pub async fn list_app_shortcut_settings(&self) -> AppResult<Vec<AppShortcut>> {
        asset_core::store::load_app_shortcut_settings_sqlx(self.db.pool())
            .await
            .map_err(AppError::from)
    }
}


/// Create a fresh migrated SQLite pool for isolated store tests.
pub async fn create_test_pool() -> sqlx::SqlitePool {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-brand-icons-store-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    asset_core::store::open_migrated_pool(&dir.join("app.db"))
        .await
        .expect("open migrated pool")
}
