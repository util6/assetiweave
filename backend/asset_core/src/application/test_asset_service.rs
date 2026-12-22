//! Test-only in-crate assembly of the `asset_service` composition root.
//!
//! `asset_core` unit tests construct `AppService` with types defined in this
//! crate. Cargo allows dev-dependency cycles, but that compiles a second
//! `asset_core` instance and breaks type identity, so the composition-root
//! sources are compiled into the test build of this crate via `#[path]`.

#[path = "../../../asset_service/src/bootstrap.rs"]
mod bootstrap;
#[path = "../../../asset_service/src/database_space.rs"]
mod database_space;
#[path = "../../../asset_service/src/delegates/mod.rs"]
mod delegates;
#[path = "../../../asset_service/src/host.rs"]
mod host;
#[path = "../../../asset_service/src/service.rs"]
mod service;
#[path = "../../../asset_service/src/settings.rs"]
mod settings;
#[path = "../../../asset_service/src/shutdown.rs"]
mod shutdown;
#[path = "../../../asset_service/src/state_revisions.rs"]
mod state_revisions;
#[path = "../../../asset_service/src/system.rs"]
mod system;
#[path = "../../../asset_service/src/task_retry.rs"]
mod task_retry;
#[path = "../../../asset_service/src/tasks_public.rs"]
mod tasks_public;
#[path = "../../../asset_service/src/workbench/mod.rs"]
pub mod workbench;

pub use host::{
    current_process_runtime, install_process_runtime, AppHost, AppRuntime, RuntimeRole,
};
pub use service::AppService;

/// Minimal in-crate stand-in for the `brand_icons` slice crate so the test
/// shim compiles without pulling `quick-xml` back into `asset_core`.
pub mod brand_icons_stub {
    #![allow(dead_code)]
    use std::sync::Arc;

    use crate::backend::application::system::TaskView;
    use crate::backend::application::{AppError, AppResult};
    use crate::backend::domain::AppShortcutIconSvg;
    use crate::backend::infrastructure::runtime::KernelRuntime;
    use crate::backend::infrastructure::tasks::TaskHandle;

    #[derive(Clone, Debug, Default)]
    pub struct BrandIconRegistryView {
        pub icons: Vec<BrandIconEntry>,
    }

    #[derive(Clone, Debug)]
    pub struct BrandIconEntry {
        pub brand_key: String,
    }

    #[derive(Clone, Debug, Default)]
    pub struct IconRegistrySourceView;

    #[derive(Clone, Debug)]
    pub struct SetBrandIconOverrideParams {
        pub brand_key: String,
        pub svg_content: Option<String>,
        pub display_icon: Option<String>,
        pub accent_color: Option<String>,
    }

    #[derive(Clone, Debug)]
    pub struct ResetBrandIconOverrideParams {
        pub brand_key: String,
    }

    #[derive(Clone, Debug)]
    pub struct AcpMarketIconCandidate {
        pub id: String,
        pub display_name: String,
        pub icon_url: Option<String>,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct LegacyShortcutIconRow {
        pub profile_id: String,
        pub display_icon: String,
        pub accent_color: String,
        pub icon_svg: Option<AppShortcutIconSvg>,
    }

    #[derive(Clone, Debug)]
    pub struct SetIconRegistrySourceParams {
        pub source: String,
    }

    #[derive(Clone)]
    pub struct BrandIconsService {
        _kernel: Arc<KernelRuntime>,
    }

    fn unsupported<T>() -> AppResult<T> {
        Err(AppError::Validation(
            "brand_icons slice is not wired inside asset_core test shim".to_string(),
        ))
    }

    impl BrandIconsService {
        pub fn new(kernel: Arc<KernelRuntime>) -> Self {
            Self { _kernel: kernel }
        }

        pub async fn list_brand_icons(&self) -> AppResult<BrandIconRegistryView> {
            unsupported()
        }

        pub async fn set_brand_icon_override(
            &self,
            _params: SetBrandIconOverrideParams,
        ) -> AppResult<BrandIconRegistryView> {
            unsupported()
        }

        pub async fn reset_brand_icon_override(
            &self,
            _brand_key: &str,
        ) -> AppResult<BrandIconRegistryView> {
            unsupported()
        }

        pub async fn cache_acp_market_icons(
            &self,
            _candidates: &[AcpMarketIconCandidate],
            _allowed_prefixes: &[String],
        ) -> AppResult<usize> {
            unsupported()
        }

        pub async fn spawn_acp_market_icon_cache_if_needed(
            &self,
            _candidates: Vec<AcpMarketIconCandidate>,
            _allowed_prefixes: Vec<String>,
        ) -> AppResult<bool> {
            unsupported()
        }

        pub async fn get_icon_registry_settings(&self) -> AppResult<IconRegistrySourceView> {
            unsupported()
        }

        pub async fn get_icon_registry_settings_with_env(
            &self,
            _env_source: Option<&str>,
        ) -> AppResult<IconRegistrySourceView> {
            unsupported()
        }

        pub async fn set_icon_registry_source(
            &self,
            _source: &str,
        ) -> AppResult<IconRegistrySourceView> {
            unsupported()
        }

        pub async fn set_icon_registry_source_with_env(
            &self,
            _source: &str,
            _env_source: Option<&str>,
        ) -> AppResult<IconRegistrySourceView> {
            unsupported()
        }

        pub async fn reset_icon_registry_source(&self) -> AppResult<IconRegistrySourceView> {
            unsupported()
        }

        pub async fn reset_icon_registry_source_with_env(
            &self,
            _env_source: Option<&str>,
        ) -> AppResult<IconRegistrySourceView> {
            unsupported()
        }

        pub async fn sync_icon_registry(&self) -> AppResult<TaskView> {
            unsupported()
        }

        pub fn spawn_sync_icon_registry_task(
            &self,
            _env_source: Option<String>,
        ) -> AppResult<TaskHandle<serde_json::Value>> {
            unsupported()
        }
    }

    pub async fn seed_builtin_brand_icons_on_startup(
        _pool: &sqlx::SqlitePool,
    ) -> AppResult<()> {
        Ok(())
    }

    pub async fn migrate_legacy_shortcut_icons_once(
        _pool: &sqlx::SqlitePool,
        _shortcuts: &[LegacyShortcutIconRow],
    ) -> AppResult<()> {
        Ok(())
    }
}

/// Minimal in-crate stand-in for the `skills` slice crate so the test shim
/// compiles without pulling the skills crate back into `asset_core`.
pub mod skills_stub {
    #![allow(dead_code, unused_variables)]
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use crate::backend::application::memory::generation_skill::GenerationSkillLibraryPort;
    use crate::backend::application::AppResult;
    use crate::backend::domain::system::ports::SourceRootLookupPort;
    use crate::backend::domain::{AppErrorView, AppShortcutIconSvg, MemorySkillBinding};
    use crate::backend::infrastructure::extensions::RegistrySnapshot;
    use crate::backend::infrastructure::runtime::KernelRuntime;
    use crate::backend::infrastructure::InfraResult;

    #[derive(Clone, Debug, Default)]
    pub struct TargetCatalog;

    impl TargetCatalog {
        pub fn builtin() -> InfraResult<Self> {
            Ok(Self)
        }

        pub fn load_with_overrides(_directory: &Path) -> InfraResult<Self> {
            Ok(Self)
        }

        pub fn load_with_overrides_readonly(_directory: &Path) -> InfraResult<Self> {
            Ok(Self)
        }
    }

    pub struct SkillsRuntime {
        target_catalog_dir: PathBuf,
        target_catalog: RegistrySnapshot<TargetCatalog>,
    }

    impl SkillsRuntime {
        pub fn new(target_catalog_dir: PathBuf, target_catalog: TargetCatalog) -> Arc<Self> {
            Arc::new(Self {
                target_catalog_dir,
                target_catalog: RegistrySnapshot::new(target_catalog),
            })
        }

        pub fn target_catalog(&self) -> Arc<TargetCatalog> {
            self.target_catalog.load()
        }

        pub fn target_catalog_dir(&self) -> &Path {
            &self.target_catalog_dir
        }

        pub fn publish_target_catalog(&self, catalog: TargetCatalog) -> Arc<TargetCatalog> {
            self.target_catalog.replace(catalog);
            self.target_catalog.load()
        }
    }

    #[derive(Clone, Debug, Default)]
    pub struct TargetProfileDescriptor;

    #[derive(Clone, Debug, Default)]
    pub struct AppOverview {
        pub source_count: usize,
        pub asset_count: usize,
        pub profile_count: usize,
        pub last_scan_status: String,
    }

    #[derive(Clone, Debug, Default)]
    pub struct Asset;

    #[derive(Clone, Debug, Default)]
    pub struct CatalogAsset;

    #[derive(Clone, Debug)]
    pub struct AppShortcutRow {
        pub profile_id: String,
        pub display_icon: String,
        pub accent_color: String,
        pub icon_svg: Option<AppShortcutIconSvg>,
    }

    #[derive(Clone)]
    pub struct SkillsService {
        kernel: Arc<KernelRuntime>,
        skills: Arc<SkillsRuntime>,
    }

    fn unsupported<T>() -> AppResult<T> {
        Err(crate::backend::application::AppError::Validation(
            "skills slice is not wired inside asset_core test shim".to_string(),
        ))
    }

    impl SkillsService {
        pub fn new(kernel: Arc<KernelRuntime>, skills: Arc<SkillsRuntime>) -> Self {
            Self { kernel, skills }
        }

        pub fn list_target_profile_descriptors(&self) -> AppResult<Vec<TargetProfileDescriptor>> {
            Ok(Vec::new())
        }

        pub async fn refresh_target_profile_descriptors(
            &self,
        ) -> AppResult<Vec<TargetProfileDescriptor>> {
            Ok(Vec::new())
        }

        pub async fn refresh_target_catalog(
            &self,
            _descriptors: Vec<TargetProfileDescriptor>,
        ) -> AppResult<Arc<TargetCatalog>> {
            Ok(self.skills.publish_target_catalog(TargetCatalog))
        }

        pub async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
            Ok(Vec::new())
        }

        pub fn generation_system_skill_root(&self) -> AppResult<PathBuf> {
            Ok(std::env::temp_dir())
        }

        pub async fn generation_skill_backup_root(&self) -> AppResult<PathBuf> {
            Ok(std::env::temp_dir())
        }

        pub async fn refresh_generation_skill_sources(&self) -> AppResult<()> {
            Ok(())
        }

        pub async fn validate_generation_skill_asset(&self, _asset_id: &str) -> AppResult<Asset> {
            unsupported()
        }

        pub async fn load_active_generation_skill_text(&self) -> AppResult<String> {
            unsupported()
        }

        pub async fn get_active_generation_skill_binding(&self) -> AppResult<MemorySkillBinding> {
            unsupported()
        }

        pub async fn duplicate_generation_skill_to_library(&self) -> AppResult<CatalogAsset> {
            unsupported()
        }

        pub async fn reset_generation_skill_to_default(&self) -> AppResult<()> {
            Ok(())
        }
    }

    #[derive(Clone)]
    pub struct SkillsSourceRootLookup {
        skills: SkillsService,
    }

    impl SkillsSourceRootLookup {
        pub fn new(skills: SkillsService) -> Self {
            Self { skills }
        }
    }

    #[async_trait::async_trait]
    impl SourceRootLookupPort for SkillsSourceRootLookup {
        async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
            self.skills.list_registered_repo_roots().await
        }
    }

    #[derive(Clone)]
    pub struct SkillsGenerationLibrary {
        skills: SkillsService,
    }

    impl SkillsGenerationLibrary {
        pub fn new(skills: SkillsService) -> Self {
            Self { skills }
        }
    }

    #[async_trait::async_trait]
    impl GenerationSkillLibraryPort for SkillsGenerationLibrary {
        fn generation_system_skill_root(&self) -> AppResult<PathBuf> {
            self.skills.generation_system_skill_root()
        }

        async fn generation_skill_backup_root(&self) -> AppResult<PathBuf> {
            self.skills.generation_skill_backup_root().await
        }

        async fn refresh_generation_skill_sources(&self) -> AppResult<()> {
            self.skills.refresh_generation_skill_sources().await
        }

        async fn validate_generation_skill_asset_id(&self, asset_id: &str) -> AppResult<()> {
            self.skills
                .validate_generation_skill_asset(asset_id)
                .await
                .map(|_| ())
        }
    }

    pub async fn seed_skill_defaults_sqlx(
        _pool: &sqlx::SqlitePool,
    ) -> AppResult<()> {
        Ok(())
    }

    pub async fn seed_skill_defaults_with_catalog(
        _pool: &sqlx::SqlitePool,
        _catalog: &TargetCatalog,
    ) -> AppResult<()> {
        Ok(())
    }

    pub async fn load_app_shortcut_settings_sqlx(
        _pool: &sqlx::SqlitePool,
    ) -> crate::backend::store::StoreResult<Vec<AppShortcutRow>> {
        Ok(Vec::new())
    }

    pub async fn count_rows_sqlx(
        _pool: &sqlx::SqlitePool,
        _table: &str,
    ) -> crate::backend::store::StoreResult<usize> {
        Ok(0)
    }

    pub async fn latest_scan_status_sqlx(
        _pool: &sqlx::SqlitePool,
    ) -> crate::backend::store::StoreResult<String> {
        Ok(String::new())
    }

    pub async fn skill_backup_root_with_home_sqlx(
        _pool: &sqlx::SqlitePool,
        _home: Option<&Path>,
    ) -> AppResult<PathBuf> {
        Ok(PathBuf::new())
    }
}
