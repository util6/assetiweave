use sqlx::SqlitePool;
use std::collections::HashMap;
use uuid::Uuid;

use super::mount_ops::*;
use super::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::catalog::AssetKind;
use crate::backend::domain::mounting::{
    ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult, AssetGroup,
    AssetGroupMountError, AssetGroupRules, SkillGroupExclusiveMountError,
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
