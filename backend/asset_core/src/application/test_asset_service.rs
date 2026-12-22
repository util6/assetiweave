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

    pub async fn seed_builtin_brand_icons_on_startup(_pool: &sqlx::SqlitePool) -> AppResult<()> {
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

    pub async fn seed_skill_defaults_sqlx(_pool: &sqlx::SqlitePool) -> AppResult<()> {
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

pub mod accounts_stub {
    #![allow(dead_code)]
    use std::sync::Arc;

    use crate::backend::application::account_ports::AccountConversationBindingPort;
    use crate::backend::application::{AppError, AppResult};
    use crate::backend::domain::agents::account::AgentAccount;
    use crate::backend::infrastructure::runtime::KernelRuntime;

    #[derive(Clone, Debug, Default)]
    pub struct AccountCreateParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountDeleteParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountDeleteResult;
    #[derive(Clone, Debug, Default)]
    pub struct AccountHealthUpdateParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountListParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountSetEnabledParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountUpdateParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountVerifyParams;
    #[derive(Clone, Debug, Default)]
    pub struct AccountVerifyResult;
    #[derive(Clone, Debug, Default)]
    pub struct AccountView;

    #[derive(Clone, Debug, Default)]
    pub struct AccountCredentialStore;

    fn unsupported<T>() -> AppResult<T> {
        Err(AppError::Validation(
            "accounts slice is not wired inside asset_core test shim".to_string(),
        ))
    }

    #[derive(Clone)]
    pub struct AccountsService {
        _kernel: Arc<KernelRuntime>,
    }

    impl AccountsService {
        pub fn new(
            kernel: Arc<KernelRuntime>,
            _conversation_binding: Arc<dyn AccountConversationBindingPort>,
        ) -> Self {
            Self { _kernel: kernel }
        }

        pub fn account_credential_store(&self) -> AccountCredentialStore {
            AccountCredentialStore
        }

        pub async fn list_accounts(
            &self,
            _params: AccountListParams,
        ) -> AppResult<Vec<AccountView>> {
            unsupported()
        }

        pub async fn get_account(&self, _account_id: &str) -> AppResult<AccountView> {
            unsupported()
        }

        pub async fn create_account(&self, _params: AccountCreateParams) -> AppResult<AccountView> {
            unsupported()
        }

        pub async fn update_account(&self, _params: AccountUpdateParams) -> AppResult<AccountView> {
            unsupported()
        }

        pub async fn set_account_enabled(
            &self,
            _params: AccountSetEnabledParams,
        ) -> AppResult<AccountView> {
            unsupported()
        }

        pub async fn update_account_health(
            &self,
            _params: AccountHealthUpdateParams,
        ) -> AppResult<AccountView> {
            unsupported()
        }

        pub async fn verify_account(
            &self,
            _params: AccountVerifyParams,
        ) -> AppResult<AccountVerifyResult> {
            unsupported()
        }

        pub async fn delete_account(
            &self,
            _params: AccountDeleteParams,
        ) -> AppResult<AccountDeleteResult> {
            unsupported()
        }

        pub async fn project_account_as_agent(
            &self,
            _account_id: &str,
        ) -> AppResult<Option<AgentAccount>> {
            unsupported()
        }

        pub fn remove_web_profile_directory(&self, _account_id: &str, _stored_path: &str) -> bool {
            false
        }
    }

    pub mod legacy_cleanup {
        use crate::backend::application::AppResult;
        use crate::backend::infrastructure::runtime::RuntimeConfig;
        use sqlx::SqlitePool;

        pub async fn cleanup_legacy_web_capture_artifacts_once_on_startup(
            _pool: &SqlitePool,
            _runtime_config: &RuntimeConfig,
        ) {
        }

        pub async fn cleanup_legacy_web_capture_artifacts_once(
            _pool: &SqlitePool,
            _runtime_config: &RuntimeConfig,
        ) -> AppResult<(usize, usize)> {
            Ok((0, 0))
        }
    }

    pub struct WebSyncSourceRebindHook;

    #[async_trait::async_trait]
    impl crate::backend::store::SourceIdRebindHook for WebSyncSourceRebindHook {
        async fn on_chatgpt_sources_rebound(
            &self,
            _conn: &mut sqlx::SqliteConnection,
            _old_source_ids: &std::collections::HashSet<String>,
            _canonical_source_id: &str,
        ) -> crate::backend::store::StoreResult<()> {
            Ok(())
        }
    }
}

/// Minimal in-crate stand-in for the `web_bridge` slice that moved to
/// `backend/web_bridge` in T13. `asset_core` unit tests do not exercise
/// web-bridge behavior; integration tests drive the real `asset_service` crate.
pub mod web_bridge_stub {
    #![allow(dead_code)]
    use std::sync::Arc;

    use crate::backend::application::system::TaskView;
    use crate::backend::application::{AppError, AppResult};
    use crate::backend::infrastructure::runtime::KernelRuntime;
    use crate::backend::infrastructure::tasks::TaskHandle;

    use super::accounts_stub::AccountsService;
    use super::conversations_stub::ConversationsService;

    /// In-crate stand-in for `web_bridge::WebBridgeRuntime`; asset_core unit
    /// tests do not hold real bridge runtime state.
    pub struct WebBridgeRuntime {
        state: Arc<WebBridgeState>,
    }

    impl WebBridgeRuntime {
        pub fn new() -> Arc<Self> {
            Arc::new(Self {
                state: Arc::new(WebBridgeState),
            })
        }

        pub fn state(&self) -> Arc<WebBridgeState> {
            Arc::clone(&self.state)
        }
    }

    /// In-crate stand-in for `web_bridge::WebBridgeState`.
    pub struct WebBridgeState;

    impl WebBridgeState {
        pub fn set_resident_active(&self, _active: bool) {}

        pub fn replace_listener_shutdown(
            &self,
            _next: Option<tokio::sync::oneshot::Sender<()>>,
        ) -> Option<tokio::sync::oneshot::Sender<()>> {
            None
        }
    }

    /// In-crate stand-in for `web_bridge::WebCompanionPairing`.
    #[derive(Clone, Debug, Default)]
    pub struct WebCompanionPairing;

    #[derive(Clone, Debug, Default)]
    pub struct BridgeAuthError;
    #[derive(Clone, Debug, Default)]
    pub struct WebBridgePairingCodeView;
    #[derive(Clone, Debug, Default)]
    pub struct WebBridgeStatusView;
    #[derive(Clone, Debug, Default)]
    pub struct WebCompanionInstanceView;
    #[derive(Clone, Debug, Default)]
    pub struct WebCompanionSyncParams;
    #[derive(Clone, Debug, Default)]
    pub struct WebCompanionSyncResult;
    #[derive(Clone, Debug, Default)]
    pub struct IngestRequest;
    #[derive(Clone, Debug, Default)]
    pub struct IngestResponse;
    #[derive(Clone, Debug, Default)]
    pub struct PairRequest;
    #[derive(Clone, Debug, Default)]
    pub struct PairResponse;
    #[derive(Clone, Debug, Default)]
    pub struct PollRequest;
    #[derive(Clone, Debug, Default)]
    pub struct PollResponse;
    #[derive(Clone, Debug, Default)]
    pub struct SyncConfig;
    #[derive(Clone, Debug, Default)]
    pub struct TaskResultRequest;
    #[derive(Clone, Debug, Default)]
    pub struct TaskResultResponse;

    fn unsupported<T>() -> AppResult<T> {
        Err(AppError::Validation(
            "web_bridge slice is not wired inside asset_core test shim".to_string(),
        ))
    }

    #[derive(Clone)]
    pub struct WebBridgeService {
        _kernel: Arc<KernelRuntime>,
        _web_bridge: Arc<WebBridgeRuntime>,
        _accounts: AccountsService,
        _conversations: ConversationsService,
    }

    impl WebBridgeService {
        pub fn new(
            kernel: Arc<KernelRuntime>,
            web_bridge: Arc<WebBridgeRuntime>,
            accounts: AccountsService,
            conversations: ConversationsService,
        ) -> Self {
            Self {
                _kernel: kernel,
                _web_bridge: web_bridge,
                _accounts: accounts,
                _conversations: conversations,
            }
        }

        pub fn local_web_bridge_server_id(&self) -> String {
            String::new()
        }

        pub async fn local_web_bridge_status(&self) -> AppResult<WebBridgeStatusView> {
            unsupported()
        }

        pub fn generate_local_web_bridge_pairing_code(&self) -> WebBridgePairingCodeView {
            WebBridgePairingCodeView
        }

        pub async fn list_web_companion_instances(
            &self,
        ) -> AppResult<Vec<WebCompanionInstanceView>> {
            unsupported()
        }

        pub async fn revoke_web_companion_instance(&self, _instance_id: &str) -> AppResult<bool> {
            unsupported()
        }

        pub async fn pair_web_companion(
            &self,
            _request: &PairRequest,
            _origin: &str,
        ) -> Result<PairResponse, BridgeAuthError> {
            Err(BridgeAuthError)
        }

        pub async fn authenticate_web_companion(
            &self,
            _token: Option<&str>,
            _origin: Option<&str>,
        ) -> Result<WebCompanionPairing, BridgeAuthError> {
            Err(BridgeAuthError)
        }

        pub async fn has_online_web_companion(&self) -> AppResult<bool> {
            unsupported()
        }

        pub async fn web_companion_sync_config(&self) -> AppResult<SyncConfig> {
            unsupported()
        }

        pub async fn web_companion_sync_config_for_sites(
            &self,
            _supported_sites: Option<&[String]>,
        ) -> AppResult<SyncConfig> {
            unsupported()
        }

        pub async fn poll_web_companion(
            &self,
            _request: &PollRequest,
        ) -> AppResult<Option<PollResponse>> {
            unsupported()
        }

        pub async fn ingest_web_companion_sessions(
            &self,
            _request: &IngestRequest,
        ) -> AppResult<IngestResponse> {
            unsupported()
        }

        pub fn settle_web_companion_task(
            &self,
            _task_id: &str,
            _request: TaskResultRequest,
        ) -> AppResult<TaskResultResponse> {
            unsupported()
        }

        pub fn start_web_companion_sync_task_view(
            &self,
            _params: WebCompanionSyncParams,
        ) -> AppResult<TaskView> {
            unsupported()
        }

        pub fn start_web_companion_sync_task(
            &self,
            _params: WebCompanionSyncParams,
        ) -> AppResult<TaskHandle<WebCompanionSyncResult>> {
            unsupported()
        }

        pub async fn set_local_web_bridge_port(
            &self,
            _port: u16,
        ) -> AppResult<WebBridgeStatusView> {
            unsupported()
        }
    }

    pub async fn start_local_web_bridge(_service: Arc<WebBridgeService>) {}

    pub async fn start_local_web_bridge_on_port(_service: Arc<WebBridgeService>, _port: u16) {}
}

#[path = "test_asset_service_conversations.rs"]
pub mod conversations_stub;

#[path = "test_asset_service_memory.rs"]
pub mod memory_stub;
