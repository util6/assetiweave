use crate::backend::application::catalog::sources::SourceScanSummary;
use crate::backend::application::catalog::GitSourcePullItemOutcome;
use crate::backend::application::memory::generation_skill::GenerationSkillLibraryPort;
use crate::backend::application::prelude::*;
use crate::backend::application::{AppResult, AppService};
use crate::backend::domain::system::ports::SourceRootLookupPort;
use crate::backend::domain::{AppErrorView, RehydrateParams, RehydrateResult, SourceProbeResult};
use crate::backend::infrastructure::tasks::{TaskContext, TaskHandle};
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

#[async_trait::async_trait]
impl SourceRootLookupPort for AppService {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        self.skills.list_registered_repo_roots().await
    }
}

#[async_trait::async_trait]
impl GenerationSkillLibraryPort for AppService {
    fn generation_system_skill_root(&self) -> AppResult<PathBuf> {
        self.skills.generation_system_skill_root()
    }

    async fn generation_skill_backup_root(&self) -> AppResult<PathBuf> {
        self.skills.generation_skill_backup_root().await
    }

    async fn refresh_generation_skill_sources(&self) -> AppResult<()> {
        self.skills.refresh_generation_skill_sources().await
    }

    async fn load_generation_skill_assets(&self) -> AppResult<Vec<Asset>> {
        self.skills.load_generation_skill_assets().await
    }

    async fn load_generation_skill_sources(&self) -> AppResult<Vec<Source>> {
        self.skills.load_generation_skill_sources().await
    }

    async fn load_generation_skill_catalog_assets(&self) -> AppResult<Vec<CatalogAsset>> {
        self.skills.load_generation_skill_catalog_assets().await
    }
}

impl AppService {
    pub async fn list_assets(&self, params: ListAssetsParams) -> AppResult<Vec<CatalogAsset>> {
        self.skills.list_assets(params).await
    }

    pub async fn update_asset_description(
        &self,
        asset_id: String,
        description: Option<String>,
    ) -> AppResult<Asset> {
        self.skills
            .update_asset_description(asset_id, description)
            .await
    }

    pub async fn delete_asset(&self, asset_id: String, unmount: bool) -> AppResult<Asset> {
        self.skills.delete_asset(asset_id, unmount).await
    }

    pub async fn list_asset_mounts(&self, asset_id: Option<&str>) -> AppResult<Vec<AssetMount>> {
        self.skills.list_asset_mounts(asset_id).await
    }

    pub async fn list_asset_mount_statuses(
        &self,
        asset_id: Option<&str>,
    ) -> AppResult<Vec<AssetMountStatus>> {
        self.skills.list_asset_mount_statuses(asset_id).await
    }

    pub async fn refresh_asset_mount_statuses(
        &self,
        asset_id: Option<&str>,
    ) -> AppResult<Vec<AssetMountStatus>> {
        self.skills.refresh_asset_mount_statuses(asset_id).await
    }

    pub async fn mount_asset_by_id(
        &self,
        asset_id: &str,
        profile_id: &str,
    ) -> AppResult<AssetMountUpdateResult> {
        self.skills.mount_asset_by_id(asset_id, profile_id).await
    }

    pub async fn unmount_asset_by_id(
        &self,
        asset_id: &str,
        profile_id: &str,
    ) -> AppResult<AssetMountUpdateResult> {
        self.skills.unmount_asset_by_id(asset_id, profile_id).await
    }

    pub async fn toggle_asset_mount(
        &self,
        asset_id: &str,
        profile_id: &str,
    ) -> AppResult<AssetMount> {
        self.skills.toggle_asset_mount(asset_id, profile_id).await
    }

    pub async fn set_asset_mount(
        &self,
        asset_id: &str,
        profile_id: &str,
        enabled: bool,
        strategy: Option<DeploymentStrategy>,
    ) -> AppResult<AssetMount> {
        self.skills
            .set_asset_mount(asset_id, profile_id, enabled, strategy)
            .await
    }

    pub async fn rehydrate_skills(&self, params: RehydrateParams) -> AppResult<RehydrateResult> {
        self.skills.rehydrate_skills(params).await
    }

    pub fn search_skills(&self, params: SkillSearchParams) -> AppResult<SkillSearchResult> {
        self.skills.search_skills(params)
    }

    pub async fn acquire_skill(&self, params: SkillAcquireParams) -> AppResult<Value> {
        self.skills.acquire_skill(params).await
    }

    pub async fn acquire_skill_with_cancellation(
        &self,
        params: SkillAcquireParams,
        cancellation: Option<&CancellationToken>,
    ) -> AppResult<Value> {
        self.skills
            .acquire_skill_with_cancellation(params, cancellation)
            .await
    }

    pub async fn acquire_skill_with_cancellation_and_progress(
        &self,
        params: SkillAcquireParams,
        cancellation: Option<&CancellationToken>,
        phase_sink: Option<&(dyn Fn(&str) + Send + Sync)>,
    ) -> AppResult<Value> {
        self.skills
            .acquire_skill_with_cancellation_and_progress(params, cancellation, phase_sink)
            .await
    }

    pub async fn list_skill_remote_sources(&self) -> AppResult<Vec<SkillRemoteSource>> {
        self.skills.list_skill_remote_sources().await
    }

    pub async fn check_skill_remote_sources(
        &self,
        params: SkillRemoteCheckParams,
    ) -> AppResult<Vec<SkillRemoteSource>> {
        self.skills.check_skill_remote_sources(params).await
    }

    pub async fn list_skills(&self) -> AppResult<Vec<CatalogAsset>> {
        self.skills.list_skills().await
    }

    pub async fn get_skill_backup_settings(&self) -> AppResult<SkillBackupSettings> {
        self.skills.get_skill_backup_settings().await
    }

    pub async fn update_skill_backup_settings(
        &self,
        params: UpdateSkillBackupSettingsParams,
    ) -> AppResult<SkillBackupSettings> {
        self.skills.update_skill_backup_settings(params).await
    }

    pub async fn backup_skill(&self, asset_id: String) -> AppResult<CatalogAsset> {
        self.skills.backup_skill(asset_id).await
    }

    pub async fn backup_skills(&self, asset_ids: Vec<String>) -> AppResult<Vec<CatalogAsset>> {
        self.skills.backup_skills(asset_ids).await
    }

    pub async fn backup_skills_with_progress<F>(
        &self,
        asset_ids: Vec<String>,
        on_progress: F,
    ) -> AppResult<Vec<CatalogAsset>>
    where
        F: FnMut(usize, Option<&str>),
    {
        self.skills
            .backup_skills_with_progress(asset_ids, on_progress)
            .await
    }

    pub async fn import_skill(&self, params: ImportSkillParams) -> AppResult<Value> {
        self.skills.import_skill(params).await
    }

    pub async fn import_skill_with_progress(
        &self,
        params: ImportSkillParams,
        phase_sink: Option<&(dyn Fn(&str) + Send + Sync)>,
    ) -> AppResult<Value> {
        self.skills
            .import_skill_with_progress(params, phase_sink)
            .await
    }

    pub async fn delete_skill(&self, params: AssetRefParams) -> AppResult<Value> {
        self.skills.delete_skill(params).await
    }

    pub async fn mount_skill(&self, params: AssetRefParams, enabled: bool) -> AppResult<Value> {
        self.skills.mount_skill(params, enabled).await
    }

    pub async fn list_raw_skill_assets(&self) -> AppResult<Vec<Asset>> {
        self.skills.list_raw_skill_assets().await
    }

    pub async fn list_skill_groups(&self) -> AppResult<Vec<AssetGroupDetail>> {
        self.skills.list_skill_groups().await
    }

    pub async fn get_skill_group(&self, group_id: String) -> AppResult<AssetGroupDetail> {
        self.skills.get_skill_group(group_id).await
    }

    pub async fn create_skill_group(&self, input: AssetGroupInput) -> AppResult<AssetGroupDetail> {
        self.skills.create_skill_group(input).await
    }

    pub async fn create_skill_group_with_members(
        &self,
        input: AssetGroupInput,
        member_asset_ids: Vec<String>,
    ) -> AppResult<AssetGroupDetail> {
        self.skills
            .create_skill_group_with_members(input, member_asset_ids)
            .await
    }

    pub async fn update_skill_group(&self, group: AssetGroup) -> AppResult<AssetGroupDetail> {
        self.skills.update_skill_group(group).await
    }

    pub async fn delete_skill_group(&self, group_id: String) -> AppResult<()> {
        self.skills.delete_skill_group(group_id).await
    }

    pub async fn set_skill_group_manual_members(
        &self,
        group_id: String,
        asset_ids: Vec<String>,
    ) -> AppResult<AssetGroupDetail> {
        self.skills
            .set_skill_group_manual_members(group_id, asset_ids)
            .await
    }

    pub async fn mount_skill_group(
        &self,
        params: SkillGroupMountParams,
        enabled: bool,
    ) -> AppResult<Value> {
        self.skills.mount_skill_group(params, enabled).await
    }

    pub async fn apply_skill_group_mount(
        &self,
        group_id: &str,
        profile_id: &str,
        enabled: bool,
    ) -> AppResult<ApplyAssetGroupMountResult> {
        self.skills
            .apply_skill_group_mount(group_id, profile_id, enabled)
            .await
    }

    pub async fn apply_skill_group_mount_with_progress<BeforeItem>(
        &self,
        group_id: &str,
        profile_id: &str,
        enabled: bool,
        before_item: BeforeItem,
    ) -> AppResult<ApplyAssetGroupMountResult>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        self.skills
            .apply_skill_group_mount_with_progress(group_id, profile_id, enabled, before_item)
            .await
    }

    pub async fn preview_skill_group_exclusive_mount(
        &self,
        input: SkillGroupExclusiveMountInput,
    ) -> AppResult<SkillGroupExclusiveMountPreview> {
        self.skills.preview_skill_group_exclusive_mount(input).await
    }

    pub async fn apply_skill_group_exclusive_mount(
        &self,
        input: SkillGroupExclusiveMountInput,
    ) -> AppResult<ApplySkillGroupExclusiveMountResult> {
        self.skills.apply_skill_group_exclusive_mount(input).await
    }

    pub async fn apply_skill_group_exclusive_mount_with_progress<BeforeItem>(
        &self,
        input: SkillGroupExclusiveMountInput,
        before_item: BeforeItem,
    ) -> AppResult<ApplySkillGroupExclusiveMountResult>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        self.skills
            .apply_skill_group_exclusive_mount_with_progress(input, before_item)
            .await
    }

    pub async fn probe_source_path(&self, raw_path: &str) -> AppResult<SourceProbeResult> {
        self.skills.probe_source_path(raw_path).await
    }

    pub async fn split_container_source(&self, source_id: &str) -> AppResult<Vec<Source>> {
        self.skills.split_container_source(source_id).await
    }

    pub async fn refresh_recorded_assets(&self) -> AppResult<Vec<Asset>> {
        self.skills.refresh_recorded_assets().await
    }

    pub async fn list_sources(&self) -> AppResult<Vec<Source>> {
        self.skills.list_sources().await
    }

    pub async fn list_skill_sources(&self) -> AppResult<Vec<Source>> {
        self.skills.list_skill_sources().await
    }

    pub async fn list_source_assets(
        &self,
        kind: Option<AssetKind>,
    ) -> AppResult<Vec<CatalogAsset>> {
        self.skills.list_source_assets(kind).await
    }

    pub async fn add_source(&self, source: SourceInput) -> AppResult<Source> {
        self.skills.add_source(source).await
    }

    pub async fn update_source(&self, source: Source) -> AppResult<Source> {
        self.skills.update_source(source).await
    }

    pub async fn delete_source(&self, id: String) -> AppResult<()> {
        self.skills.delete_source(id).await
    }

    pub async fn add_source_with_options(&self, params: SourceAddParams) -> AppResult<Value> {
        self.skills.add_source_with_options(params).await
    }

    pub async fn remove_source(&self, params: SourceRemoveParams) -> AppResult<Value> {
        self.skills.remove_source(params).await
    }

    pub async fn scan_sources(&self, params: SourceScanParams) -> AppResult<Vec<CatalogAsset>> {
        self.skills.scan_sources(params).await
    }

    pub async fn scan_skill_sources(&self) -> AppResult<Vec<CatalogAsset>> {
        self.skills.scan_skill_sources().await
    }

    pub fn start_source_scan_pipeline(
        &self,
        params: SourceScanParams,
        skill_sources_only: bool,
    ) -> AppResult<TaskHandle<SourceScanSummary>> {
        self.skills
            .start_source_scan_pipeline(params, skill_sources_only)
    }

    pub async fn scan_sources_with_task_context(
        &self,
        params: SourceScanParams,
        context: &TaskContext,
        skill_sources_only: bool,
    ) -> AppResult<Vec<CatalogAsset>> {
        self.skills
            .scan_sources_with_task_context(params, context, skill_sources_only)
            .await
    }

    pub async fn pull_git_sources_with_progress<IsCancelled, OnItem>(
        &self,
        source_ids: &[String],
        is_cancelled: IsCancelled,
        on_item: OnItem,
    ) -> AppResult<Vec<GitSourcePullItemOutcome>>
    where
        IsCancelled: Fn() -> bool,
        OnItem: FnMut(usize, usize, &GitSourcePullItemOutcome),
    {
        self.skills
            .pull_git_sources_with_progress(source_ids, is_cancelled, on_item)
            .await
    }
}
