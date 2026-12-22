use crate::backend::application::mounting::mounts::{
    BatchMountWorkflowInput, BatchMountWorkflowOutput, BatchMountWorkflowResult,
};
use crate::backend::application::mounting::pipelines::{
    BatchMountPipelineSummary, MigrateTargetPipelineSummary, RehydratePipelineSummary,
};
use crate::backend::application::prelude::*;
use crate::backend::application::{AppResult, AppService};
use crate::backend::domain::{
    MigrateTargetToManifestResult, RehydrateParams, RehydrateResult, SkillBatchMountOutcome,
    SkillDoctorReport, SkillGroupUnionMountOutcome, TargetReconcileResult,
};
use crate::backend::infrastructure::tasks::TaskHandle;

impl AppService {
    pub async fn diagnose_skill_health(&self) -> AppResult<SkillDoctorReport> {
        self.skills.diagnose_skill_health().await
    }

    pub async fn run_batch_mount_workflow_with_progress<BeforeItem>(
        &self,
        input: BatchMountWorkflowInput,
        before_item: BeforeItem,
    ) -> AppResult<BatchMountWorkflowOutput>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        self.skills
            .run_batch_mount_workflow_with_progress(input, before_item)
            .await
    }

    pub async fn apply_explicit_mount_with_progress<BeforeItem>(
        &self,
        asset_ids: Vec<String>,
        profile_id: &str,
        enabled: bool,
        before_item: BeforeItem,
    ) -> AppResult<BatchMountWorkflowResult>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        self.skills
            .apply_explicit_mount_with_progress(asset_ids, profile_id, enabled, before_item)
            .await
    }

    pub fn start_batch_mount_pipeline(
        &self,
        input: BatchMountWorkflowInput,
    ) -> AppResult<TaskHandle<BatchMountPipelineSummary>> {
        self.skills.start_batch_mount_pipeline(input)
    }

    pub fn start_skill_batch_mount_pipeline(
        &self,
        asset_ids: Vec<String>,
        profile_ids: Vec<String>,
        enabled: bool,
        dry_run: bool,
    ) -> AppResult<TaskHandle<BatchMountPipelineSummary>> {
        self.skills
            .start_skill_batch_mount_pipeline(asset_ids, profile_ids, enabled, dry_run)
    }

    pub fn start_migrate_target_to_manifest_pipeline(
        &self,
        target_id: String,
        dry_run: bool,
    ) -> AppResult<TaskHandle<MigrateTargetPipelineSummary>> {
        self.skills
            .start_migrate_target_to_manifest_pipeline(target_id, dry_run)
    }

    pub async fn run_migrate_target_pipeline_task(
        &self,
        target_id: String,
        dry_run: bool,
    ) -> AppResult<MigrateTargetToManifestResult> {
        self.skills
            .run_migrate_target_pipeline_task(target_id, dry_run)
            .await
    }

    pub fn start_rehydrate_skills_pipeline(
        &self,
        params: RehydrateParams,
    ) -> AppResult<TaskHandle<RehydratePipelineSummary>> {
        self.skills.start_rehydrate_skills_pipeline(params)
    }

    pub async fn run_rehydrate_skills_pipeline_task(
        &self,
        params: RehydrateParams,
    ) -> AppResult<RehydrateResult> {
        self.skills.run_rehydrate_skills_pipeline_task(params).await
    }

    pub async fn list_profiles(&self) -> AppResult<Vec<TargetProfile>> {
        self.skills.list_profiles().await
    }

    pub async fn create_profile(&self, input: TargetProfileInput) -> AppResult<TargetProfile> {
        self.skills.create_profile(input).await
    }

    pub async fn update_profile(&self, profile: TargetProfile) -> AppResult<TargetProfile> {
        self.skills.update_profile(profile).await
    }

    pub async fn delete_profile(&self, id: String) -> AppResult<()> {
        self.skills.delete_profile(id).await
    }

    pub async fn list_app_shortcuts(&self) -> AppResult<Vec<AppShortcut>> {
        self.skills.list_app_shortcuts().await
    }

    pub async fn list_app_shortcut_settings(&self) -> AppResult<Vec<AppShortcut>> {
        self.skills.list_app_shortcut_settings().await
    }

    pub async fn update_app_shortcuts(
        &self,
        shortcuts: Vec<AppShortcut>,
    ) -> AppResult<Vec<AppShortcut>> {
        self.skills.update_app_shortcuts(shortcuts).await
    }

    pub async fn reconcile_target(
        &self,
        target_id: &str,
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult> {
        self.skills.reconcile_target(target_id, dry_run).await
    }

    pub async fn reconcile_all_targets(
        &self,
        dry_run: bool,
    ) -> AppResult<Vec<TargetReconcileResult>> {
        self.skills.reconcile_all_targets(dry_run).await
    }

    pub async fn migrate_target_to_manifest(
        &self,
        target_id: &str,
        dry_run: bool,
    ) -> AppResult<MigrateTargetToManifestResult> {
        self.skills
            .migrate_target_to_manifest(target_id, dry_run)
            .await
    }

    pub async fn apply_skill_batch_mount(
        &self,
        asset_ids: Vec<String>,
        profile_ids: Vec<String>,
        enabled: bool,
        dry_run: bool,
    ) -> AppResult<SkillBatchMountOutcome> {
        self.skills
            .apply_skill_batch_mount(asset_ids, profile_ids, enabled, dry_run)
            .await
    }

    pub async fn unmount_all_managed_skill_mounts(
        &self,
        profile_ids: Vec<String>,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<SkillBatchMountOutcome> {
        self.skills
            .unmount_all_managed_skill_mounts(profile_ids, dry_run, yes)
            .await
    }

    pub async fn apply_skill_group_union_mount(
        &self,
        group_ids: Vec<String>,
        profile_ids: Vec<String>,
        enabled: bool,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<SkillGroupUnionMountOutcome> {
        self.skills
            .apply_skill_group_union_mount(group_ids, profile_ids, enabled, dry_run, yes)
            .await
    }
}
