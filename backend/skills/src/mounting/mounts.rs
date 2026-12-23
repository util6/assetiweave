use crate::catalog::Asset;
use crate::mounting::types::SkillGroupExclusiveMountInput;
use crate::mounting::{
    ApplyAssetGroupMountResult, ApplySkillGroupExclusiveMountResult, AssetMountUpdateResult,
    TargetProfile,
};
use serde::Serialize;

use crate::service::SkillsService;
use asset_core::contracts::{AppError, AppResult};

#[derive(Debug, Clone, Serialize)]
pub struct BatchMountWorkflowResult {
    pub requested_count: usize,
    pub updated_count: usize,
    pub error_count: usize,
    pub results: Vec<AssetMountUpdateResult>,
    pub errors: Vec<BatchMountItemError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchMountItemError {
    pub asset_id: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub enum BatchMountWorkflowInput {
    Explicit {
        asset_ids: Vec<String>,
        profile_id: String,
        enabled: bool,
    },
    Group {
        group_id: String,
        profile_id: String,
        enabled: bool,
    },
    Exclusive {
        group_ids: Vec<String>,
        profile_id: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(untagged)]
pub enum BatchMountWorkflowOutput {
    Explicit(BatchMountWorkflowResult),
    Group(ApplyAssetGroupMountResult),
    Exclusive(ApplySkillGroupExclusiveMountResult),
}

impl SkillsService {
    pub async fn run_batch_mount_workflow_with_progress<BeforeItem>(
        &self,
        input: BatchMountWorkflowInput,
        mut before_item: BeforeItem,
    ) -> AppResult<BatchMountWorkflowOutput>
    where
        BeforeItem: FnMut(usize, usize, &str) -> AppResult<()>,
    {
        match input {
            BatchMountWorkflowInput::Explicit {
                asset_ids,
                profile_id,
                enabled,
            } => self
                .apply_explicit_mount_with_progress(asset_ids, &profile_id, enabled, before_item)
                .await
                .map(BatchMountWorkflowOutput::Explicit),
            BatchMountWorkflowInput::Group {
                group_id,
                profile_id,
                enabled,
            } => super::groups::apply_skill_group_mount_record_with_progress(
                self.kernel.pool(),
                &group_id,
                &profile_id,
                enabled,
                before_item,
            )
            .await
            .map(BatchMountWorkflowOutput::Group),
            BatchMountWorkflowInput::Exclusive {
                group_ids,
                profile_id,
            } => super::groups::apply_skill_group_exclusive_mount_record_with_progress(
                self.kernel.pool(),
                &SkillGroupExclusiveMountInput {
                    group_ids,
                    profile_id,
                    mount_selected: true,
                    dry_run: false,
                },
                |index, total, asset_id| before_item(index, total, asset_id),
            )
            .await
            .map(BatchMountWorkflowOutput::Exclusive),
        }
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
        let total = asset_ids.len();
        if total == 0 {
            return Ok(BatchMountWorkflowResult {
                requested_count: 0,
                updated_count: 0,
                error_count: 0,
                results: Vec::new(),
                errors: Vec::new(),
            });
        }

        let pool = self.kernel.pool();
        let profile = crate::mounting::profile_ops::load_target_profile_sqlx(pool, profile_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;

        let all_assets = crate::catalog::asset_repo::load_assets_sqlx(pool, None).await?;
        let asset_by_id = all_assets
            .iter()
            .map(|asset| (asset.id.as_str(), asset))
            .collect::<std::collections::HashMap<_, _>>();

        let all_sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;

        if enabled {
            let mut seen = std::collections::BTreeSet::new();
            let candidates = asset_ids
                .iter()
                .filter_map(|asset_id| asset_by_id.get(asset_id.as_str()).copied())
                .filter(|asset| seen.insert(asset.id.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            super::name_conflicts::ensure_no_asset_name_conflicts(&candidates, &all_sources)?;
        }

        let source_by_id = all_sources
            .iter()
            .map(|source| (source.id.as_str(), source))
            .collect::<std::collections::HashMap<_, _>>();

        let mut results = Vec::new();
        let mut errors = Vec::new();
        let mut unmount_assets = Vec::new();
        let mut mount_assets = Vec::new();
        for asset_id in &asset_ids {
            match asset_by_id.get(asset_id.as_str()) {
                Some(&asset) => {
                    if !enabled {
                        unmount_assets.push(asset);
                    } else {
                        match source_by_id.get(asset.source_id.as_str()) {
                            Some(&source) => mount_assets.push((asset, source)),
                            None => errors.push(BatchMountItemError {
                                asset_id: asset_id.clone(),
                                message: format!("source not found: {}", asset.source_id),
                            }),
                        }
                    }
                }
                None => errors.push(BatchMountItemError {
                    asset_id: asset_id.clone(),
                    message: format!("asset not found: {asset_id}"),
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
            &all_assets,
            &all_sources,
            before_item,
        )
        .await?;
        if let Some(batch) = applied.pop() {
            results.extend(batch.updates);
            for err in batch.errors {
                errors.push(BatchMountItemError {
                    asset_id: err.asset_id,
                    message: err.message,
                });
            }
        }

        Ok(BatchMountWorkflowResult {
            requested_count: total,
            updated_count: results.len(),
            error_count: errors.len(),
            results,
            errors,
        })
    }
}

pub async fn load_mount_asset_and_profile(
    pool: &sqlx::SqlitePool,
    asset_id: &str,
    profile_id: &str,
) -> AppResult<(Asset, TargetProfile)> {
    let asset = crate::catalog::asset_repo::load_asset_sqlx(pool, asset_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("asset not found: {asset_id}")))?;
    let profile = crate::mounting::profile_ops::load_target_profile_sqlx(pool, profile_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;
    AppResult::Ok((asset, profile))
}

#[cfg(test)]
#[path = "mounts_tests.rs"]
mod tests;
