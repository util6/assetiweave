use crate::catalog::{Asset, AssetKind};
use crate::mounting::params::SkillGroupMountParams;
use crate::mounting::types::{AssetGroupInput, SkillGroupExclusiveMountInput};
use crate::mounting::{
    ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult, AssetGroup, AssetGroupDetail,
    SkillGroupExclusiveMountPreview,
};
use chrono::Utc;
use serde_json::{json, Value};

use crate::service::SkillsService;
use asset_core::contracts::{AppError, AppResult};

impl SkillsService {
    /// Read-only raw skill listing (without catalog content-hash deduplication).
    pub async fn list_raw_skill_assets(&self) -> AppResult<Vec<Asset>> {
        Ok(
            crate::catalog::asset_repo::load_assets_sqlx(
                self.kernel.pool(),
                Some(AssetKind::Skill),
            )
            .await?,
        )
    }

    /// Read-only group listing: never mutates SQLite or prunes rows.
    pub async fn list_skill_groups(&self) -> AppResult<Vec<AssetGroupDetail>> {
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        Ok(crate::catalog::group_repo::load_skill_group_details_sqlx(pool, &assets).await?)
    }

    /// Read-only group lookup: never mutates SQLite or prunes rows.
    pub async fn get_skill_group(&self, group_id: String) -> AppResult<AssetGroupDetail> {
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        Ok(
            crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group_id, &assets)
                .await?,
        )
    }

    pub async fn create_skill_group(&self, input: AssetGroupInput) -> AppResult<AssetGroupDetail> {
        let now = Utc::now().to_rfc3339();
        let group = crate::mounting::groups::asset_group_from_input(input, now.clone(), now);
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        crate::catalog::group_repo::upsert_asset_group_sqlx(pool, &group).await?;
        Ok(
            crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group.id, &assets)
                .await?,
        )
    }

    /// Create a skill group and its initial manual members atomically in one
    /// SQLite transaction with a single `skills` revision bump.
    pub async fn create_skill_group_with_members(
        &self,
        input: AssetGroupInput,
        member_asset_ids: Vec<String>,
    ) -> AppResult<AssetGroupDetail> {
        let now = Utc::now().to_rfc3339();
        let group = crate::mounting::groups::asset_group_from_input(input, now.clone(), now);
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        crate::catalog::group_repo::create_asset_group_with_members_sqlx(
            pool,
            &group,
            &member_asset_ids,
            &assets,
        )
        .await?;
        Ok(
            crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group.id, &assets)
                .await?,
        )
    }

    pub async fn update_skill_group(&self, group: AssetGroup) -> AppResult<AssetGroupDetail> {
        let mut group = group;
        group.updated_at = Utc::now().to_rfc3339();
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        let before_detail = match crate::catalog::group_repo::load_skill_group_detail_sqlx(
            pool, &group.id, &assets,
        )
        .await
        {
            Ok(detail) => Some(detail),
            Err(asset_core::db::StoreError::NotFound(_)) => None,
            Err(error) => return Err(error.into()),
        };
        crate::catalog::group_repo::upsert_asset_group_sqlx(pool, &group).await?;
        let after_detail =
            crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group.id, &assets)
                .await?;
        if let Some(before_detail) = before_detail.as_ref() {
            crate::mounting::groups::auto_mount_added_group_members_sqlx(
                pool,
                before_detail,
                &after_detail,
                &assets,
            )
            .await;
        }
        Ok(after_detail)
    }

    pub async fn delete_skill_group(&self, group_id: String) -> AppResult<()> {
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group_id, &assets).await?;
        Ok(crate::catalog::group_repo::delete_asset_group_sqlx(pool, &group_id).await?)
    }

    pub async fn set_skill_group_manual_members(
        &self,
        group_id: String,
        asset_ids: Vec<String>,
    ) -> AppResult<AssetGroupDetail> {
        let pool = self.kernel.pool();
        let assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        let before_detail =
            crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group_id, &assets)
                .await?;
        crate::catalog::group_repo::replace_asset_group_members_sqlx(
            pool, &group_id, &asset_ids, &assets,
        )
        .await?;
        let after_detail =
            crate::catalog::group_repo::load_skill_group_detail_sqlx(pool, &group_id, &assets)
                .await?;
        crate::mounting::groups::auto_mount_added_group_members_sqlx(
            pool,
            &before_detail,
            &after_detail,
            &assets,
        )
        .await;
        Ok(after_detail)
    }

    pub async fn mount_skill_group(
        &self,
        params: SkillGroupMountParams,
        enabled: bool,
    ) -> AppResult<Value> {
        if !enabled && !params.dry_run && !params.yes {
            return Err(AppError::Validation(
                "skill.group.unmount requires --yes".to_string(),
            ));
        }
        if params.dry_run {
            let pool = self.kernel.pool();
            let assets =
                crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
            let detail = crate::catalog::group_repo::load_skill_group_detail_sqlx(
                pool,
                &params.group_id,
                &assets,
            )
            .await?;
            if enabled {
                let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
                let asset_by_id = assets
                    .iter()
                    .map(|asset| (asset.id.as_str(), asset))
                    .collect::<std::collections::HashMap<_, _>>();
                let member_assets = detail
                    .members
                    .iter()
                    .filter_map(|member| {
                        asset_by_id.get(member.asset_id.as_str()).copied().cloned()
                    })
                    .collect::<Vec<_>>();
                crate::mounting::name_conflicts::ensure_no_asset_name_conflicts(
                    &member_assets,
                    &sources,
                )?;
            }
            return Ok(json!({
                "dry_run": true,
                "group_id": params.group_id,
                "profile_id": params.profile_id,
                "enabled": enabled,
                "requested_count": detail.members.len()
            }));
        }
        let result: ApplyAssetGroupMountResult = self
            .apply_skill_group_mount(&params.group_id, &params.profile_id, enabled)
            .await?;
        Ok(json!(result))
    }

    pub async fn apply_skill_group_mount(
        &self,
        group_id: &str,
        profile_id: &str,
        enabled: bool,
    ) -> AppResult<ApplyAssetGroupMountResult> {
        self.apply_skill_group_mount_with_progress(group_id, profile_id, enabled, |_, _, _| Ok(()))
            .await
    }

    pub async fn apply_skill_group_mount_with_progress<BeforeItem>(
        &self,
        group_id: &str,
        profile_id: &str,
        enabled: bool,
        mut before_item: BeforeItem,
    ) -> AppResult<ApplyAssetGroupMountResult>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        match self
            .run_batch_mount_workflow_with_progress(
                crate::mounting::mounts::BatchMountWorkflowInput::Group {
                    group_id: group_id.to_string(),
                    profile_id: profile_id.to_string(),
                    enabled,
                },
                |index, total, asset_id| before_item(index, total, asset_id),
            )
            .await?
        {
            crate::mounting::mounts::BatchMountWorkflowOutput::Group(result) => Ok(result),
            _ => unreachable!("group workflow returns a group result"),
        }
    }

    pub async fn preview_skill_group_exclusive_mount(
        &self,
        input: SkillGroupExclusiveMountInput,
    ) -> AppResult<SkillGroupExclusiveMountPreview> {
        crate::mounting::groups::build_skill_group_exclusive_mount_preview_sqlx(
            self.kernel.pool(),
            &input,
        )
        .await
    }

    pub async fn apply_skill_group_exclusive_mount(
        &self,
        input: SkillGroupExclusiveMountInput,
    ) -> AppResult<ApplySkillGroupExclusiveMountResult> {
        self.apply_skill_group_exclusive_mount_with_progress(input, |_, _, _| Ok(()))
            .await
    }

    pub async fn apply_skill_group_exclusive_mount_with_progress<BeforeItem>(
        &self,
        input: SkillGroupExclusiveMountInput,
        mut before_item: BeforeItem,
    ) -> AppResult<ApplySkillGroupExclusiveMountResult>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        match self
            .run_batch_mount_workflow_with_progress(
                crate::mounting::mounts::BatchMountWorkflowInput::Exclusive {
                    group_ids: input.group_ids,
                    profile_id: input.profile_id,
                },
                |index, total, asset_id| before_item(index, total, asset_id),
            )
            .await?
        {
            crate::mounting::mounts::BatchMountWorkflowOutput::Exclusive(result) => Ok(result),
            _ => unreachable!("exclusive workflow returns an exclusive result"),
        }
    }
}
