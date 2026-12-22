//! Minimal in-crate stand-in for the `conversations` slice crate so the
//! `asset_core` test shim compiles without pulling tantivy/zstd back in.
#![allow(dead_code, unused_variables)]
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::backend::application::account_ports::{
    AccountConversationBindingPort, AccountConversationStreamSpec, ResolvedWebBindingContext,
};
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::system::ports::{MemoryReferencePort, SourceRootLookupPort};
use crate::backend::infrastructure::agent_execution::{
    AiExecutionCancellation, AiExecutionError, AiExecutionProgressSink, AiExecutionResult,
};
use crate::backend::infrastructure::runtime::KernelRuntime;
use crate::backend::infrastructure::tasks::TaskHandle;
use crate::backend::store::{MigrationHook, SourceIdRebindHook, StoreResult};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use tokio_util::sync::CancellationToken;

fn unsupported<T>() -> AppResult<T> {
    Err(AppError::Validation(
        "conversations slice is not wired inside asset_core test shim".to_string(),
    ))
}

pub const PACKAGES_DIR_NAME: &str = "packages";

macro_rules! stub_types {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Clone, Debug, Default)]
            pub struct $name;
        )*
    };
}

stub_types!(
    ActionAvailability,
    ConversationAdapterCatalogRefreshParams,
    ConversationAdapterCatalogRelease,
    ConversationAdapterEnablement,
    ConversationAdapterLocalRegisterParams,
    ConversationAdapterPackage,
    ConversationAdapterPackageCatalogEntry,
    ConversationAdapterPackageCatalogParams,
    ConversationAdapterPackageChangeAction,
    ConversationAdapterPackageChangeParams,
    ConversationAdapterPackageChangePreflight,
    ConversationAdapterPackageInspectParams,
    ConversationAdapterPackageInspection,
    ConversationAdapterPackageInstallParams,
    ConversationAdapterPackageReleaseListParams,
    ConversationAdapterPackageUninstallParams,
    ConversationAdapterPackageUpdateCheckParams,
    ConversationAdapterPackageUpdatePolicyParams,
    ConversationAdapterPackageUpdateStatus,
    ConversationAdapterPackageVersion,
    ConversationAdapterPackageVersionChangeParams,
    ConversationAdapterUnregisterParams,
    ConversationAdapterWorkspaceUpgradeParams,
    ConversationBlockDetail,
    ConversationBlockGetParams,
    ConversationBlockListParams,
    ConversationBlockLocator,
    ConversationCardDetail,
    ConversationCardGetParams,
    ConversationCleanupCandidateParams,
    ConversationCleanupCandidateReport,
    ConversationCleanupParams,
    ConversationCleanupReport,
    ConversationCommandProjection,
    ConversationCommandProjectionParams,
    ConversationDataAuditParams,
    ConversationDataRepairParams,
    ConversationDataRollbackParams,
    ConversationDatabaseMergeParams,
    ConversationDatabaseMergeReport,
    ConversationImportResult,
    ConversationIncrementalSearchParams,
    ConversationOutline,
    ConversationOutlineDetailLevel,
    ConversationOutlineParams,
    ConversationPartTranslationUpdateParams,
    ConversationRecordKind,
    ConversationScriptCatalogEntry,
    ConversationScriptCatalogParams,
    ConversationScriptInstallParams,
    ConversationSearchIndexRebuildReport,
    ConversationSearchIndexStatus,
    ConversationSearchParams,
    ConversationSearchResult,
    ConversationSearchTaskResultGetParams,
    ConversationSearchTaskSummary,
    ConversationSessionDetail,
    ConversationSessionExportParams,
    ConversationSessionGetParams,
    ConversationSessionListItem,
    ConversationSessionListParams,
    ConversationSessionOutlineParams,
    ConversationStream,
    ConversationSyncOptions,
    ConversationSyncParams,
    ConversationTranslationModelsResult,
    ConversationTranslationRequest,
    ConversationTranslationResult,
    ConversationTurnDetail,
    ConversationTurnGetParams,
    ConversationTurnListParams,
    ExternalAdapterProgressListener,
    ExternalAdapterRegisterParams,
    ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams,
    ExternalAdapterScaffoldResult,
    ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams,
    ExternalAdapterValidationResult,
    LegacyReprojectionReport,
    ModelPriceEntryDto,
    ModelPricingCatalogDto,
    ModelPricingSourceDto,
    ModelPricingStatusDto,
    ModelPricingSyncResultDto,
    ModelTagDefinitionDto,
    ModelTagUpsertInputDto,
    PluginEnablement,
    PreparedConversationCardTranslation,
    PromptOptimizationRequest,
    PromptOptimizationResult,
    TieredFetchOutcome,
    UsageDashboardDto,
    UsageDashboardFilter,
);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConversationAdapterTrustState {
    #[default]
    BuiltIn,
}

#[derive(Clone, Debug, Default)]
pub struct ConversationAdapter {
    pub trust_state: ConversationAdapterTrustState,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ConversationAdapterRuntimeKind;

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct ConversationAdapterRuntimeStatus {
    pub kind: ConversationAdapterRuntimeKind,
    pub available: bool,
    pub required_version: Option<String>,
}

pub struct ConversationsRuntime {
    import_gate: tokio::sync::Mutex<()>,
    builtin_adapters: Arc<Vec<ConversationAdapter>>,
}

impl ConversationsRuntime {
    pub fn new(adapters: Vec<ConversationAdapter>) -> Arc<Self> {
        Arc::new(Self {
            import_gate: tokio::sync::Mutex::new(()),
            builtin_adapters: Arc::new(adapters),
        })
    }

    pub fn import_gate(&self) -> &tokio::sync::Mutex<()> {
        &self.import_gate
    }

    pub fn builtin_adapters(&self) -> Arc<Vec<ConversationAdapter>> {
        Arc::clone(&self.builtin_adapters)
    }

    pub fn store_search_result(&self, _task_id: impl Into<String>, _r: ConversationSearchResult) {}

    pub fn get_search_result(&self, _task_id: &str) -> Option<ConversationSearchResult> {
        None
    }
}

#[derive(Default)]
pub struct ConversationsMigrationHook;

impl ConversationsMigrationHook {
    pub fn with_source_id_rebind(_hook: Arc<dyn SourceIdRebindHook>) -> Self {
        Self
    }
}

impl MigrationHook for ConversationsMigrationHook {
    fn after_migrate<'a>(
        &'a self,
        _db_path: &'a Path,
        _pool: &'a SqlitePool,
    ) -> crate::backend::store::MigrationHookFuture<'a> {
        Box::pin(async { Ok(false) })
    }
}

#[derive(Clone)]
pub struct ConversationsService;

impl ConversationsService {
    pub fn new(
        _kernel: Arc<KernelRuntime>,
        _runtime: Arc<ConversationsRuntime>,
        _memory_refs: Arc<dyn MemoryReferencePort>,
        _source_roots: Arc<dyn SourceRootLookupPort>,
    ) -> Self {
        Self
    }

    pub async fn install_conversation_adapter_package_release(
        &self,
        _p: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn list_conversation_adapter_package_releases(
        &self,
        _p: ConversationAdapterPackageReleaseListParams,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        unsupported()
    }
    pub async fn refresh_conversation_adapter_catalogs(
        &self,
        _p: ConversationAdapterCatalogRefreshParams,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        unsupported()
    }
    pub async fn check_conversation_adapter_package_updates(
        &self,
        _p: ConversationAdapterPackageUpdateCheckParams,
    ) -> AppResult<Vec<ConversationAdapterPackageUpdateStatus>> {
        unsupported()
    }
    pub async fn set_conversation_adapter_package_update_policy(
        &self,
        _p: ConversationAdapterPackageUpdatePolicyParams,
    ) -> AppResult<ConversationAdapterPackage> {
        unsupported()
    }
    pub fn start_conversation_adapter_package_pipeline(
        &self,
        _p: ConversationAdapterPackageInstallParams,
        _a: ConversationAdapterPackageChangeAction,
    ) -> AppResult<TaskHandle<Value>> {
        unsupported()
    }
    pub async fn conversation_payload_policy_reparse_required(&self) -> AppResult<bool> {
        unsupported()
    }
    pub async fn list_conversation_adapters(&self) -> AppResult<Vec<ConversationAdapter>> {
        unsupported()
    }
    pub fn scaffold_conversation_adapter(
        &self,
        _p: ExternalAdapterScaffoldParams,
    ) -> AppResult<ExternalAdapterScaffoldResult> {
        unsupported()
    }
    pub fn validate_conversation_adapter(
        &self,
        _p: ExternalAdapterValidateParams,
    ) -> AppResult<ExternalAdapterValidationResult> {
        unsupported()
    }
    pub async fn list_conversation_adapter_runtime_statuses(
        &self,
    ) -> AppResult<Vec<ConversationAdapterRuntimeStatus>> {
        unsupported()
    }
    pub async fn register_conversation_adapter(
        &self,
        _p: ExternalAdapterRegisterParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn unregister_conversation_adapter(
        &self,
        _p: ConversationAdapterUnregisterParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn try_run_conversation_adapter(
        &self,
        _p: ExternalAdapterTryRunParams,
    ) -> AppResult<ExternalAdapterRunResult> {
        unsupported()
    }
    pub async fn project_conversation_command_parts(
        &self,
        _p: ConversationCommandProjectionParams,
    ) -> AppResult<Vec<ConversationCommandProjection>> {
        unsupported()
    }
    pub async fn list_conversation_streams(&self) -> AppResult<Vec<ConversationStream>> {
        unsupported()
    }
    pub async fn save_conversation_stream(&self, _s: &ConversationStream) -> AppResult<()> {
        unsupported()
    }
    pub async fn conversation_last_sync_at(&self, _a: Option<&str>) -> AppResult<Option<String>> {
        unsupported()
    }
    pub async fn reproject_legacy_stored_sessions(
        &self,
        _s: Option<&str>,
        _a: Option<&str>,
        _e: &BTreeSet<String>,
        _c: Option<&CancellationToken>,
    ) -> AppResult<LegacyReprojectionReport> {
        unsupported()
    }
    pub async fn load_plugin_enablement(&self) -> AppResult<PluginEnablement> {
        unsupported()
    }
    pub async fn declare_adapter_plugin_enabled(&self, _a: &str) -> AppResult<()> {
        unsupported()
    }
    pub async fn set_conversation_adapter_enabled(
        &self,
        _a: &str,
        _e: bool,
    ) -> AppResult<ConversationAdapterEnablement> {
        unsupported()
    }
    pub async fn install_conversation_adapter_package(
        &self,
        _p: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn update_conversation_adapter_package(
        &self,
        _p: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn uninstall_conversation_adapter_package(
        &self,
        _p: ConversationAdapterPackageUninstallParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn install_conversation_script(
        &self,
        _p: ConversationScriptInstallParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn list_conversation_adapter_packages(
        &self,
        _p: ConversationAdapterPackageCatalogParams,
    ) -> AppResult<Vec<ConversationAdapterPackageCatalogEntry>> {
        unsupported()
    }
    pub async fn list_conversation_script_catalog(
        &self,
        _p: ConversationScriptCatalogParams,
    ) -> AppResult<Vec<ConversationScriptCatalogEntry>> {
        unsupported()
    }
    pub async fn load_conversation_adapter_packages(
        &self,
    ) -> AppResult<Vec<ConversationAdapterPackage>> {
        unsupported()
    }
    pub async fn load_conversation_adapter_package(
        &self,
        _id: &str,
    ) -> AppResult<Option<ConversationAdapterPackage>> {
        unsupported()
    }
    pub async fn load_conversation_adapter_package_versions(
        &self,
        _id: &str,
    ) -> AppResult<Vec<ConversationAdapterPackageVersion>> {
        unsupported()
    }
    pub async fn list_installed_conversation_adapter_package_versions(
        &self,
        _p: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Vec<ConversationAdapterPackageVersion>> {
        unsupported()
    }
    pub async fn load_conversation_adapter_package_by_adapter(
        &self,
        _id: &str,
    ) -> AppResult<Option<ConversationAdapterPackage>> {
        unsupported()
    }
    pub async fn save_conversation_adapter_package(
        &self,
        _p: &ConversationAdapterPackage,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn switch_conversation_adapter_package_version(
        &self,
        _p: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn rollback_conversation_adapter_package_version(
        &self,
        _p: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn delete_conversation_adapter_package_version(
        &self,
        _p: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn activate_installed_conversation_adapter_package_version(
        &self,
        _pkg: &str,
        _v: &str,
        _a: ConversationAdapterPackageChangeAction,
        _d: bool,
        _y: bool,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn ensure_conversation_adapter_package_runtime_ready(
        &self,
        _a: &ConversationAdapter,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn refresh_conversation_adapter_package_runtime(
        &self,
        _p: &mut ConversationAdapterPackage,
        _a: Option<&ConversationAdapter>,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn upgrade_conversation_adapter_workspace(
        &self,
        _p: ConversationAdapterWorkspaceUpgradeParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn inspect_conversation_adapter_package(
        &self,
        _p: ConversationAdapterPackageInspectParams,
    ) -> AppResult<ConversationAdapterPackageInspection> {
        unsupported()
    }
    pub async fn register_conversation_adapter_local(
        &self,
        _p: ConversationAdapterLocalRegisterParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn register_conversation_adapter_dev(
        &self,
        _d: Option<String>,
        _dev: bool,
        _dry: bool,
        _y: bool,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn prepare_conversation_adapter_package_change(
        &self,
        _p: ConversationAdapterPackageChangeParams,
    ) -> AppResult<ConversationAdapterPackageChangePreflight> {
        unsupported()
    }
    pub async fn sync_conversations_with_control<F>(
        &self,
        _p: ConversationSyncParams,
        _c: Option<&CancellationToken>,
        _t: Option<&str>,
        _o: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        unsupported()
    }
    pub async fn sync_conversations_with_control_and_options<F>(
        &self,
        _p: ConversationSyncParams,
        _c: Option<&CancellationToken>,
        _t: Option<&str>,
        _o: &mut F,
        _opt: ConversationSyncOptions,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        unsupported()
    }
    pub async fn sync_conversations(&self, _p: ConversationSyncParams) -> AppResult<Value> {
        unsupported()
    }
    pub async fn sync_conversations_with_progress<F>(
        &self,
        _p: ConversationSyncParams,
        _o: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        unsupported()
    }
    pub async fn sync_conversations_with_progress_and_cancellation<F>(
        &self,
        _p: ConversationSyncParams,
        _c: Option<&CancellationToken>,
        _o: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        unsupported()
    }
    pub async fn sync_conversations_for_presync(
        &self,
        _p: ConversationSyncParams,
        _c: Option<&CancellationToken>,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn sync_conversations_for_presync_with_budget(
        &self,
        _p: ConversationSyncParams,
        _b: Duration,
    ) -> AppResult<Value> {
        unsupported()
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn sync_single_conversation_source(
        &self,
        _s: &ConversationStream,
        _p: &ConversationSyncParams,
        _rk: Option<ConversationRecordKind>,
        _set: &Value,
        _c: Option<&CancellationToken>,
        _pl: Option<ExternalAdapterProgressListener>,
        _od: &mut (dyn FnMut(String) + Send),
    ) -> AppResult<Option<Value>> {
        unsupported()
    }
}

#[path = "test_asset_service_conversations_ops.rs"]
mod ops;
pub use ops::*;
