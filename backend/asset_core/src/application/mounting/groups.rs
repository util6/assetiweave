use sqlx::SqlitePool;
use std::collections::{BTreeSet, HashMap, HashSet};
use uuid::Uuid;

use super::mount_ops::*;
use super::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::catalog::{Asset, AssetKind, SourceOrigin};
use crate::backend::domain::mounting::{
    ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult, AssetGroup, AssetGroupDetail,
    AssetGroupMountError, AssetGroupRules, DeploymentStrategy, SkillGroupExclusiveMountError,
};

pub async fn apply_skill_group_mount_record(
    pool: &SqlitePool,
    group_id: &str,
    profile_id: &str,
    enabled: bool,
) -> AppResult<ApplyAssetGroupMountResult> {
    apply_skill_group_mount_record_with_progress(pool, group_id, profile_id, enabled, |_, _, _| {
        Ok(())
    })
    .await
}

pub async fn apply_skill_group_mount_record_with_progress<BeforeItem>(
    pool: &SqlitePool,
    group_id: &str,
    profile_id: &str,
    enabled: bool,
    before_item: BeforeItem,
) -> AppResult<ApplyAssetGroupMountResult>
where
    BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
{
    let assets = crate::backend::store::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
    let detail =
        crate::backend::store::load_skill_group_detail_sqlx(pool, group_id, &assets).await?;
    let sources = crate::backend::store::load_sources_sqlx(pool).await?;
    let profile = crate::backend::application::mounting::profile_ops::load_target_profile_sqlx(
        pool, profile_id,
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;

    if !detail.group.enabled {
        return Err(AppError::Validation(format!(
            "asset group is disabled: {}",
            detail.group.name
        )));
    }

    let mut mounts = Vec::new();
    let mut statuses = Vec::new();
    let mut errors = Vec::new();
    let asset_by_id = assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset))
        .collect::<HashMap<_, _>>();
    let source_by_id = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect::<HashMap<_, _>>();
    if enabled {
        let mut seen = std::collections::BTreeSet::new();
        let candidates = detail
            .members
            .iter()
            .filter_map(|member| asset_by_id.get(member.asset_id.as_str()).copied())
            .filter(|asset| seen.insert(asset.id.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        super::name_conflicts::ensure_no_asset_name_conflicts(&candidates, &sources)?;
    }
    let mut unmount_assets = Vec::new();
    let mut mount_assets = Vec::new();
    for member in &detail.members {
        match asset_by_id.get(member.asset_id.as_str()) {
            Some(&asset) if enabled => match source_by_id.get(asset.source_id.as_str()) {
                Some(&source) => mount_assets.push((asset, source)),
                None => errors.push(AssetGroupMountError {
                    asset_id: member.asset_id.clone(),
                    message: format!("source not found: {}", asset.source_id),
                }),
            },
            Some(&asset) => unmount_assets.push(asset),
            None => errors.push(AssetGroupMountError {
                asset_id: member.asset_id.clone(),
                message: format!("asset not found: {}", member.asset_id),
            }),
        }
    }

    let plans = vec![super::batch_apply::ProfileBatchPlan {
        profile: &profile,
        unmount_assets,
        mount_assets,
    }];
    let mut applied = super::batch_apply::execute_multi_profile_batch(
        pool,
        &plans,
        &assets,
        &sources,
        before_item,
    )
    .await?;
    if let Some(batch) = applied.pop() {
        for update in batch.updates {
            mounts.push(update.mount);
            statuses.push(update.status);
        }
        for error in batch.errors {
            errors.push(AssetGroupMountError {
                asset_id: error.asset_id,
                message: error.message,
            });
        }
    }

    Ok(ApplyAssetGroupMountResult {
        group_id: group_id.to_string(),
        profile_id: profile_id.to_string(),
        enabled,
        requested_count: detail.members.len(),
        updated_count: mounts.len(),
        error_count: errors.len(),
        mounts,
        statuses,
        errors,
    })
}

pub async fn apply_skill_group_exclusive_mount_record(
    pool: &SqlitePool,
    input: &SkillGroupExclusiveMountInput,
) -> AppResult<ApplySkillGroupExclusiveMountResult> {
    apply_skill_group_exclusive_mount_record_with_progress(pool, input, |_, _, _| Ok(())).await
}

pub async fn apply_skill_group_exclusive_mount_record_with_progress<BeforeItem>(
    pool: &SqlitePool,
    input: &SkillGroupExclusiveMountInput,
    before_item: BeforeItem,
) -> AppResult<ApplySkillGroupExclusiveMountResult>
where
    BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
{
    let preview = build_skill_group_exclusive_mount_preview_sqlx(pool, input).await?;
    let profile_id = &preview.profile_id;
    let assets = crate::backend::store::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
    let sources = crate::backend::store::load_sources_sqlx(pool).await?;
    let profile = crate::backend::application::mounting::profile_ops::load_target_profile_sqlx(
        pool, profile_id,
    )
    .await?
    .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;
    let asset_by_id = assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset))
        .collect::<HashMap<_, _>>();
    let source_by_id = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect::<HashMap<_, _>>();
    let mut statuses = Vec::new();
    let mut errors = Vec::new();

    for item in &preview.keep {
        if let Some(asset) = asset_by_id.get(item.asset_id.as_str()) {
            let inspection =
                crate::backend::application::mounting::targeting::inspect_mount(&profile, asset)?;
            statuses.push(asset_mount_status(&asset.id, &profile.id, inspection));
        }
    }

    let mut unmount_assets = Vec::new();
    for item in &preview.unmount {
        match asset_by_id.get(item.asset_id.as_str()) {
            Some(&asset) => unmount_assets.push(asset),
            None => errors.push(SkillGroupExclusiveMountError {
                asset_id: item.asset_id.clone(),
                name: item.name.clone(),
                message: format!("asset not found: {}", item.asset_id),
            }),
        }
    }

    let mut mount_assets = Vec::new();
    for item in &preview.mount {
        match asset_by_id.get(item.asset_id.as_str()) {
            Some(&asset) => match source_by_id.get(asset.source_id.as_str()) {
                Some(&source) => mount_assets.push((asset, source)),
                None => errors.push(SkillGroupExclusiveMountError {
                    asset_id: item.asset_id.clone(),
                    name: item.name.clone(),
                    message: format!("source not found: {}", asset.source_id),
                }),
            },
            None => errors.push(SkillGroupExclusiveMountError {
                asset_id: item.asset_id.clone(),
                name: item.name.clone(),
                message: format!("asset not found: {}", item.asset_id),
            }),
        }
    }

    let name_by_id: HashMap<&str, &str> = preview
        .unmount
        .iter()
        .chain(preview.mount.iter())
        .map(|item| (item.asset_id.as_str(), item.name.as_str()))
        .collect();
    let plans = vec![super::batch_apply::ProfileBatchPlan {
        profile: &profile,
        unmount_assets,
        mount_assets,
    }];
    let mut applied = super::batch_apply::execute_multi_profile_batch(
        pool,
        &plans,
        &assets,
        &sources,
        before_item,
    )
    .await?;
    if let Some(batch) = applied.pop() {
        for update in batch.updates {
            statuses.push(update.status);
        }
        for error in batch.errors {
            let name = name_by_id
                .get(error.asset_id.as_str())
                .map(|v| (*v).to_string())
                .or(error.asset_name)
                .unwrap_or_else(|| error.asset_id.clone());
            errors.push(SkillGroupExclusiveMountError {
                asset_id: error.asset_id,
                name,
                message: error.message,
            });
        }
    }

    Ok(ApplySkillGroupExclusiveMountResult {
        preview,
        statuses,
        errors,
    })
}

pub use super::groups_exclusive_preview::*;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct AutoMountAddedMembersReport {
    pub matched_profile_ids: Vec<String>,
    pub mounted_count: usize,
    pub skipped_count: usize,
    pub error_count: usize,
}

/// Automatically mount newly added members of a group onto every target profile
/// where all previous effective members of that group were already mounted.
///
/// Group membership persistence has already committed before this runs; any
/// unexpected error is logged and swallowed so saving the group never fails.
pub async fn auto_mount_added_group_members_sqlx(
    pool: &SqlitePool,
    before_detail: &AssetGroupDetail,
    after_detail: &AssetGroupDetail,
    skill_assets: &[Asset],
) {
    if let Err(error) =
        try_auto_mount_added_group_members_sqlx(pool, before_detail, after_detail, skill_assets)
            .await
    {
        tracing::warn!(
            action = "skill_group.members.auto_mount.error",
            group_id = %after_detail.group.id,
            group_name = %after_detail.group.name,
            error = %error,
            "自动挂载分组成员失败，已忽略以保持分组成员保存成功"
        );
    }
}

pub(crate) async fn try_auto_mount_added_group_members_sqlx(
    pool: &SqlitePool,
    before_detail: &AssetGroupDetail,
    after_detail: &AssetGroupDetail,
    skill_assets: &[Asset],
) -> AppResult<AutoMountAddedMembersReport> {
    let mut report = AutoMountAddedMembersReport::default();
    if !before_detail.group.enabled || !after_detail.group.enabled {
        return Ok(report);
    }

    let skill_by_id: HashMap<&str, &Asset> = skill_assets
        .iter()
        .filter(|asset| asset.kind == AssetKind::Skill)
        .map(|asset| (asset.id.as_str(), asset))
        .collect();

    let before_member_ids: BTreeSet<&str> = before_detail
        .members
        .iter()
        .map(|member| member.asset_id.as_str())
        .filter(|asset_id| skill_by_id.contains_key(*asset_id))
        .collect();
    if before_member_ids.is_empty() {
        return Ok(report);
    }

    let mut seen_added = BTreeSet::new();
    let added_assets: Vec<&Asset> = after_detail
        .members
        .iter()
        .map(|member| member.asset_id.as_str())
        .filter(|asset_id| !before_member_ids.contains(*asset_id))
        .filter(|asset_id| seen_added.insert(*asset_id))
        .filter_map(|asset_id| skill_by_id.get(asset_id).copied())
        .collect();
    if added_assets.is_empty() {
        return Ok(report);
    }

    let enabled_mounts = crate::backend::store::load_enabled_asset_mounts_sqlx(pool, None).await?;
    if enabled_mounts.is_empty() {
        return Ok(report);
    }
    let mut enabled_by_profile: HashMap<&str, HashSet<&str>> = HashMap::new();
    for mount in &enabled_mounts {
        if mount.enabled {
            enabled_by_profile
                .entry(mount.profile_id.as_str())
                .or_default()
                .insert(mount.asset_id.as_str());
        }
    }

    let profiles =
        crate::backend::application::mounting::profile_ops::load_target_profiles_sqlx(pool).await?;
    let mounted_profiles: Vec<_> = profiles
        .iter()
        .filter(|profile| {
            profile.enabled
                && profile.supported_kinds.contains(&AssetKind::Skill)
                && profile.include.kinds.contains(&AssetKind::Skill)
                && matches!(
                    profile.deployment_strategy,
                    DeploymentStrategy::SymlinkToSource
                        | DeploymentStrategy::ManifestReference
                        | DeploymentStrategy::ConfigMerge
                )
        })
        .filter(|profile| {
            enabled_by_profile
                .get(profile.id.as_str())
                .is_some_and(|mounted_ids| {
                    before_member_ids
                        .iter()
                        .all(|asset_id| mounted_ids.contains(*asset_id))
                })
        })
        .collect();
    if mounted_profiles.is_empty() {
        return Ok(report);
    }

    report.matched_profile_ids = mounted_profiles
        .iter()
        .map(|profile| profile.id.clone())
        .collect();

    let sources = crate::backend::store::load_sources_sqlx(pool).await?;
    let all_assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
    let source_by_id: HashMap<&str, &_> = sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect();
    let all_asset_by_id: HashMap<&str, &Asset> = all_assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset))
        .collect();

    let mut candidate_assets = Vec::new();
    for asset in added_assets {
        let Some(&source) = source_by_id.get(asset.source_id.as_str()) else {
            report.skipped_count += 1;
            tracing::warn!(
                action = "skill_group.members.auto_mount.skipped",
                group_id = %after_detail.group.id,
                asset_id = %asset.id,
                skill_name = %asset.name,
                reason = "source_not_found",
                "跳过自动挂载：来源不存在"
            );
            continue;
        };
        if matches!(
            source.source_origin,
            SourceOrigin::AppTarget | SourceOrigin::AppLocal
        ) {
            report.skipped_count += 1;
            tracing::warn!(
                action = "skill_group.members.auto_mount.skipped",
                group_id = %after_detail.group.id,
                asset_id = %asset.id,
                skill_name = %asset.name,
                reason = "app_local_source",
                "跳过自动挂载：应用本地 skill 需先备份"
            );
            continue;
        }
        candidate_assets.push((asset, source));
    }

    if candidate_assets.is_empty() {
        return Ok(report);
    }

    let mountable_owned: Vec<Asset> = candidate_assets
        .iter()
        .map(|(asset, _)| (*asset).clone())
        .collect();
    let internal_conflicts =
        super::name_conflicts::detect_asset_name_conflicts(&mountable_owned, &sources);
    let conflicted_ids: HashSet<String> = internal_conflicts
        .into_iter()
        .flat_map(|conflict| conflict.members.into_iter().map(|member| member.asset_id))
        .collect();
    if !conflicted_ids.is_empty() {
        for (asset, _) in candidate_assets
            .iter()
            .filter(|(asset, _)| conflicted_ids.contains(&asset.id))
        {
            report.skipped_count += 1;
            tracing::warn!(
                action = "skill_group.members.auto_mount.skipped",
                group_id = %after_detail.group.id,
                asset_id = %asset.id,
                skill_name = %asset.name,
                reason = "added_batch_name_conflict",
                "跳过自动挂载：新增成员之间存在同名冲突"
            );
        }
        candidate_assets.retain(|(asset, _)| !conflicted_ids.contains(&asset.id));
    }

    if candidate_assets.is_empty() {
        return Ok(report);
    }

    let mut plans = Vec::new();
    for profile in mounted_profiles {
        let already_mounted_ids = enabled_by_profile.get(profile.id.as_str());
        let occupied_link_names: HashSet<String> = already_mounted_ids
            .into_iter()
            .flat_map(|ids| ids.iter())
            .filter_map(|asset_id| all_asset_by_id.get(*asset_id).copied())
            .map(super::targeting::target_link_name)
            .collect();

        let mut mount_assets = Vec::new();
        for &(asset, source) in &candidate_assets {
            if already_mounted_ids.is_some_and(|ids| ids.contains(asset.id.as_str())) {
                continue;
            }
            let link_name = super::targeting::target_link_name(asset);
            if occupied_link_names.contains(&link_name) {
                report.skipped_count += 1;
                tracing::warn!(
                    action = "skill_group.members.auto_mount.skipped",
                    group_id = %after_detail.group.id,
                    profile_id = %profile.id,
                    asset_id = %asset.id,
                    skill_name = %asset.name,
                    link_name = %link_name,
                    reason = "target_link_name_conflict",
                    "跳过自动挂载：目标已挂载同名 skill"
                );
                continue;
            }
            mount_assets.push((asset, source));
        }

        if !mount_assets.is_empty() {
            plans.push(super::batch_apply::ProfileBatchPlan {
                profile,
                unmount_assets: Vec::new(),
                mount_assets,
            });
        }
    }

    if plans.is_empty() {
        return Ok(report);
    }

    let applied = super::batch_apply::execute_multi_profile_batch(
        pool,
        &plans,
        &all_assets,
        &sources,
        |_, _, _| Ok(()),
    )
    .await?;
    for batch in applied {
        report.mounted_count += batch.updates.len();
        report.error_count += batch.errors.len();
        for error in batch.errors {
            tracing::warn!(
                action = "skill_group.members.auto_mount.error",
                group_id = %after_detail.group.id,
                profile_id = %batch.profile_id,
                asset_id = %error.asset_id,
                error = %error.message,
                "自动挂载分组成员到目标失败"
            );
        }
    }

    if report.mounted_count > 0 || report.error_count > 0 {
        tracing::info!(
            action = "skill_group.members.auto_mount",
            group_id = %after_detail.group.id,
            group_name = %after_detail.group.name,
            profile_count = report.matched_profile_ids.len(),
            mounted_count = report.mounted_count,
            skipped_count = report.skipped_count,
            error_count = report.error_count,
            "分组成员新增自动挂载完成"
        );
    }

    Ok(report)
}

pub fn asset_group_from_input(
    input: AssetGroupInput,
    created_at: String,
    updated_at: String,
) -> AssetGroup {
    AssetGroup {
        id: input.id.unwrap_or_else(|| Uuid::new_v4().to_string()),
        name: input.name,
        description: input.description,
        color: input.color.unwrap_or_else(|| "#10b981".to_string()),
        asset_kind: AssetKind::Skill,
        display_icon: input.display_icon,
        icon_svg: input.icon_svg,
        enabled: input.enabled.unwrap_or(true),
        sort_order: input.sort_order.unwrap_or(0),
        rules: input.rules.unwrap_or(AssetGroupRules {
            source_ids: vec![],
            relative_path_globs: vec![],
            name_contains: None,
        }),
        created_at,
        updated_at,
    }
}

#[cfg(test)]
#[path = "groups_tests.rs"]
mod tests;
