use crate::conversations::{
    ConversationAdapter, ConversationAdapterCatalogRefreshParams,
    ConversationAdapterCatalogRelease, ConversationAdapterEnablement,
    ConversationAdapterLocalRegisterParams, ConversationAdapterPackage,
    ConversationAdapterPackageCatalogEntry, ConversationAdapterPackageCatalogParams,
    ConversationAdapterPackageChangeAction, ConversationAdapterPackageChangeParams,
    ConversationAdapterPackageChangePreflight, ConversationAdapterPackageInspectParams,
    ConversationAdapterPackageInspection, ConversationAdapterPackageInstallParams,
    ConversationAdapterPackageReleaseListParams, ConversationAdapterPackageUninstallParams,
    ConversationAdapterPackageUpdateCheckParams, ConversationAdapterPackageUpdatePolicyParams,
    ConversationAdapterPackageUpdateStatus, ConversationAdapterPackageVersion,
    ConversationAdapterPackageVersionChangeParams, ConversationAdapterRuntimeStatus,
    ConversationAdapterUnregisterParams, ConversationAdapterWorkspaceUpgradeParams,
    ConversationCommandProjection, ConversationCommandProjectionParams, ConversationRecordKind,
    ConversationScriptCatalogEntry, ConversationScriptCatalogParams,
    ConversationScriptInstallParams, ConversationStream, ConversationSyncParams,
    ExternalAdapterProgressListener, ExternalAdapterRegisterParams, ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult, ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams, ExternalAdapterValidationResult, LegacyReprojectionReport,
};
#[cfg(test)]
use crate::conversations::{ConversationSyncOptions, PluginEnablement};
use crate::AppService;
use asset_core::application::prelude::*;
use asset_core::application::AppResult;
use asset_core::infrastructure::tasks::TaskHandle;
use std::collections::BTreeSet;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

impl AppService {
    pub async fn install_conversation_adapter_package_release(
        &self,
        params: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        self.conversations
            .install_conversation_adapter_package_release(params)
            .await
    }

    pub async fn list_conversation_adapter_package_releases(
        &self,
        params: ConversationAdapterPackageReleaseListParams,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        self.conversations
            .list_conversation_adapter_package_releases(params)
            .await
    }

    pub async fn refresh_conversation_adapter_catalogs(
        &self,
        params: ConversationAdapterCatalogRefreshParams,
    ) -> AppResult<Vec<ConversationAdapterCatalogRelease>> {
        self.conversations
            .refresh_conversation_adapter_catalogs(params)
            .await
    }

    pub async fn check_conversation_adapter_package_updates(
        &self,
        params: ConversationAdapterPackageUpdateCheckParams,
    ) -> AppResult<Vec<ConversationAdapterPackageUpdateStatus>> {
        self.conversations
            .check_conversation_adapter_package_updates(params)
            .await
    }

    pub async fn set_conversation_adapter_package_update_policy(
        &self,
        params: ConversationAdapterPackageUpdatePolicyParams,
    ) -> AppResult<ConversationAdapterPackage> {
        self.conversations
            .set_conversation_adapter_package_update_policy(params)
            .await
    }

    pub fn start_conversation_adapter_package_pipeline(
        &self,
        params: ConversationAdapterPackageInstallParams,
        action: ConversationAdapterPackageChangeAction,
    ) -> AppResult<TaskHandle<Value>> {
        self.conversations
            .start_conversation_adapter_package_pipeline(params, action)
    }

    pub async fn conversation_payload_policy_reparse_required(&self) -> AppResult<bool> {
        self.conversations
            .conversation_payload_policy_reparse_required()
            .await
    }

    pub async fn list_conversation_adapters(&self) -> AppResult<Vec<ConversationAdapter>> {
        self.conversations.list_conversation_adapters().await
    }

    pub fn scaffold_conversation_adapter(
        &self,
        params: ExternalAdapterScaffoldParams,
    ) -> AppResult<ExternalAdapterScaffoldResult> {
        self.conversations.scaffold_conversation_adapter(params)
    }

    pub fn validate_conversation_adapter(
        &self,
        params: ExternalAdapterValidateParams,
    ) -> AppResult<ExternalAdapterValidationResult> {
        self.conversations.validate_conversation_adapter(params)
    }

    pub async fn list_conversation_adapter_runtime_statuses(
        &self,
    ) -> AppResult<Vec<ConversationAdapterRuntimeStatus>> {
        self.conversations
            .list_conversation_adapter_runtime_statuses()
            .await
    }

    pub async fn register_conversation_adapter(
        &self,
        params: ExternalAdapterRegisterParams,
    ) -> AppResult<Value> {
        self.conversations
            .register_conversation_adapter(params)
            .await
    }

    pub async fn unregister_conversation_adapter(
        &self,
        params: ConversationAdapterUnregisterParams,
    ) -> AppResult<Value> {
        self.conversations
            .unregister_conversation_adapter(params)
            .await
    }

    pub async fn try_run_conversation_adapter(
        &self,
        params: ExternalAdapterTryRunParams,
    ) -> AppResult<ExternalAdapterRunResult> {
        self.conversations
            .try_run_conversation_adapter(params)
            .await
    }

    pub async fn project_conversation_command_parts(
        &self,
        params: ConversationCommandProjectionParams,
    ) -> AppResult<Vec<ConversationCommandProjection>> {
        self.conversations
            .project_conversation_command_parts(params)
            .await
    }

    pub async fn list_conversation_streams(&self) -> AppResult<Vec<ConversationStream>> {
        self.conversations.list_conversation_streams().await
    }

    pub async fn save_conversation_stream(&self, stream: &ConversationStream) -> AppResult<()> {
        self.conversations.save_conversation_stream(stream).await
    }

    pub async fn conversation_last_sync_at(
        &self,
        adapter_id: Option<&str>,
    ) -> AppResult<Option<String>> {
        self.conversations
            .conversation_last_sync_at(adapter_id)
            .await
    }

    #[allow(dead_code)]
    pub async fn reproject_legacy_stored_sessions(
        &self,
        source_id: Option<&str>,
        adapter_id: Option<&str>,
        exclude_session_ids: &BTreeSet<String>,
        cancellation: Option<&CancellationToken>,
    ) -> AppResult<LegacyReprojectionReport> {
        self.conversations
            .reproject_legacy_stored_sessions(
                source_id,
                adapter_id,
                exclude_session_ids,
                cancellation,
            )
            .await
    }

    #[cfg(test)]
    pub async fn load_plugin_enablement(&self) -> AppResult<PluginEnablement> {
        self.conversations.load_plugin_enablement().await
    }

    #[cfg(test)]
    pub async fn declare_adapter_plugin_enabled(&self, adapter_id: &str) -> AppResult<()> {
        self.conversations
            .declare_adapter_plugin_enabled(adapter_id)
            .await
    }

    pub async fn set_conversation_adapter_enabled(
        &self,
        adapter_id: &str,
        enabled: bool,
    ) -> AppResult<ConversationAdapterEnablement> {
        self.conversations
            .set_conversation_adapter_enabled(adapter_id, enabled)
            .await
    }

    pub async fn install_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        self.conversations
            .install_conversation_adapter_package(params)
            .await
    }

    pub async fn update_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageInstallParams,
    ) -> AppResult<Value> {
        self.conversations
            .update_conversation_adapter_package(params)
            .await
    }

    pub async fn uninstall_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageUninstallParams,
    ) -> AppResult<Value> {
        self.conversations
            .uninstall_conversation_adapter_package(params)
            .await
    }

    pub async fn install_conversation_script(
        &self,
        params: ConversationScriptInstallParams,
    ) -> AppResult<Value> {
        self.conversations.install_conversation_script(params).await
    }

    pub async fn list_conversation_adapter_packages(
        &self,
        params: ConversationAdapterPackageCatalogParams,
    ) -> AppResult<Vec<ConversationAdapterPackageCatalogEntry>> {
        self.conversations
            .list_conversation_adapter_packages(params)
            .await
    }

    pub async fn list_conversation_script_catalog(
        &self,
        params: ConversationScriptCatalogParams,
    ) -> AppResult<Vec<ConversationScriptCatalogEntry>> {
        self.conversations
            .list_conversation_script_catalog(params)
            .await
    }

    pub async fn load_conversation_adapter_packages(
        &self,
    ) -> AppResult<Vec<ConversationAdapterPackage>> {
        self.conversations
            .load_conversation_adapter_packages()
            .await
    }

    pub async fn load_conversation_adapter_package(
        &self,
        package_id: &str,
    ) -> AppResult<Option<ConversationAdapterPackage>> {
        self.conversations
            .load_conversation_adapter_package(package_id)
            .await
    }

    pub async fn load_conversation_adapter_package_versions(
        &self,
        package_id: &str,
    ) -> AppResult<Vec<ConversationAdapterPackageVersion>> {
        self.conversations
            .load_conversation_adapter_package_versions(package_id)
            .await
    }

    pub async fn list_installed_conversation_adapter_package_versions(
        &self,
        params: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Vec<ConversationAdapterPackageVersion>> {
        self.conversations
            .list_installed_conversation_adapter_package_versions(params)
            .await
    }

    pub async fn load_conversation_adapter_package_by_adapter(
        &self,
        adapter_id: &str,
    ) -> AppResult<Option<ConversationAdapterPackage>> {
        self.conversations
            .load_conversation_adapter_package_by_adapter(adapter_id)
            .await
    }

    pub async fn save_conversation_adapter_package(
        &self,
        package: &ConversationAdapterPackage,
    ) -> AppResult<()> {
        self.conversations
            .save_conversation_adapter_package(package)
            .await
    }

    pub async fn switch_conversation_adapter_package_version(
        &self,
        params: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Value> {
        self.conversations
            .switch_conversation_adapter_package_version(params)
            .await
    }

    pub async fn rollback_conversation_adapter_package_version(
        &self,
        params: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Value> {
        self.conversations
            .rollback_conversation_adapter_package_version(params)
            .await
    }

    pub async fn delete_conversation_adapter_package_version(
        &self,
        params: ConversationAdapterPackageVersionChangeParams,
    ) -> AppResult<Value> {
        self.conversations
            .delete_conversation_adapter_package_version(params)
            .await
    }

    pub async fn activate_installed_conversation_adapter_package_version(
        &self,
        package_id: &str,
        version: &str,
        action: ConversationAdapterPackageChangeAction,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<Value> {
        self.conversations
            .activate_installed_conversation_adapter_package_version(
                package_id, version, action, dry_run, yes,
            )
            .await
    }

    pub async fn ensure_conversation_adapter_package_runtime_ready(
        &self,
        adapter: &ConversationAdapter,
    ) -> AppResult<()> {
        self.conversations
            .ensure_conversation_adapter_package_runtime_ready(adapter)
            .await
    }

    pub async fn refresh_conversation_adapter_package_runtime(
        &self,
        package: &mut ConversationAdapterPackage,
        adapter: Option<&ConversationAdapter>,
    ) -> AppResult<()> {
        self.conversations
            .refresh_conversation_adapter_package_runtime(package, adapter)
            .await
    }

    pub async fn upgrade_conversation_adapter_workspace(
        &self,
        params: ConversationAdapterWorkspaceUpgradeParams,
    ) -> AppResult<Value> {
        self.conversations
            .upgrade_conversation_adapter_workspace(params)
            .await
    }

    pub async fn inspect_conversation_adapter_package(
        &self,
        params: ConversationAdapterPackageInspectParams,
    ) -> AppResult<ConversationAdapterPackageInspection> {
        self.conversations
            .inspect_conversation_adapter_package(params)
            .await
    }

    pub async fn register_conversation_adapter_local(
        &self,
        params: ConversationAdapterLocalRegisterParams,
    ) -> AppResult<Value> {
        self.conversations
            .register_conversation_adapter_local(params)
            .await
    }

    pub async fn register_conversation_adapter_dev(
        &self,
        package_dir: Option<String>,
        developer: bool,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<Value> {
        self.conversations
            .register_conversation_adapter_dev(package_dir, developer, dry_run, yes)
            .await
    }

    pub async fn prepare_conversation_adapter_package_change(
        &self,
        params: ConversationAdapterPackageChangeParams,
    ) -> AppResult<ConversationAdapterPackageChangePreflight> {
        self.conversations
            .prepare_conversation_adapter_package_change(params)
            .await
    }

    pub async fn sync_conversations_with_control<F>(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&CancellationToken>,
        task_id: Option<&str>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.conversations
            .sync_conversations_with_control(params, cancellation, task_id, on_progress)
            .await
    }

    #[cfg(test)]
    pub async fn sync_conversations_with_control_and_options<F>(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&CancellationToken>,
        task_id: Option<&str>,
        on_progress: &mut F,
        options: ConversationSyncOptions,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.conversations
            .sync_conversations_with_control_and_options(
                params,
                cancellation,
                task_id,
                on_progress,
                options,
            )
            .await
    }

    pub async fn sync_conversations(&self, params: ConversationSyncParams) -> AppResult<Value> {
        self.conversations.sync_conversations(params).await
    }

    pub async fn sync_conversations_with_progress<F>(
        &self,
        params: ConversationSyncParams,
        on_progress: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.conversations
            .sync_conversations_with_progress(params, on_progress)
            .await
    }

    pub async fn sync_conversations_with_progress_and_cancellation<F>(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&CancellationToken>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>, &[String]) + Send,
    {
        self.conversations
            .sync_conversations_with_progress_and_cancellation(params, cancellation, on_progress)
            .await
    }

    #[cfg(test)]
    pub async fn sync_conversations_for_presync(
        &self,
        params: ConversationSyncParams,
        cancellation: Option<&CancellationToken>,
    ) -> AppResult<Value> {
        self.conversations
            .sync_conversations_for_presync(params, cancellation)
            .await
    }

    pub async fn sync_conversations_for_presync_with_budget(
        &self,
        params: ConversationSyncParams,
        budget: Duration,
    ) -> AppResult<Value> {
        self.conversations
            .sync_conversations_for_presync_with_budget(params, budget)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn sync_single_conversation_source(
        &self,
        source: &ConversationStream,
        params: &ConversationSyncParams,
        record_kind: Option<ConversationRecordKind>,
        settings: &Value,
        cancellation: Option<&CancellationToken>,
        progress_listener: Option<ExternalAdapterProgressListener>,
        on_progress_detail: &mut (dyn FnMut(String) + Send),
    ) -> AppResult<Option<Value>> {
        self.conversations
            .sync_single_conversation_source(
                source,
                params,
                record_kind,
                settings,
                cancellation,
                progress_listener,
                on_progress_detail,
            )
            .await
    }
}
