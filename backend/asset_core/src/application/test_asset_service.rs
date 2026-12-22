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
