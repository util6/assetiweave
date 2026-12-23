//! `aiwc skill group switch` 互斥挂载切换编排（#466）。
//!
//! 复用 T01 共享同名冲突预检的 `AppService::preview_skill_group_exclusive_mount`
//! 与 `apply_skill_group_exclusive_mount`：未显式 `--yes` 或传入 `--dry-run` 时
//! 只调用预览并返回只读计划（零副作用）；`--yes` 且非 `--dry-run` 才执行收敛。
//! 同名冲突在预览/执行前均整批原子拒绝并映射为 `NAME_CONFLICT`。

use anyhow::{Context, Result};
use asset_service::skills::{
    Asset, AssetMountStatus, SkillGroupExclusiveMountError, SkillGroupExclusiveMountPreview,
    TargetProfile,
};
use std::collections::{HashMap, HashSet};

use crate::error::CliError;
use crate::service::resolve::resolve_profile_ref;
use crate::service::CliService;
use crate::view_models::skill_actions::{SkillActionErrorView, SkillGroupSummaryView};
use crate::view_models::skill_mounts::SkillMountStatusRow;
use crate::view_models::skill_switch::{
    SkillGroupSwitchItemView, SkillGroupSwitchSkippedView, SkillGroupSwitchViewModel,
};

struct AppliedSwitchSnapshot<'a> {
    statuses: &'a [AssetMountStatus],
    errors: &'a [SkillGroupExclusiveMountError],
    asset_by_id: &'a HashMap<String, Asset>,
    source_names: &'a HashMap<String, String>,
}

impl CliService {
    /// `aiwc skill group switch <GROUP_REF>... --profile <PROFILE_REF> [--dry-run] [--yes]`。
    pub async fn switch_skill_group(
        &self,
        group_refs: Vec<String>,
        profile_ref: &str,
        dry_run: bool,
        yes: bool,
    ) -> Result<SkillGroupSwitchViewModel> {
        let groups = self.resolve_group_refs_dedup(&group_refs).await?;
        if groups.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "at least one GROUP_REF is required").into(),
            );
        }
        if let Some(disabled) = groups.iter().find(|detail| !detail.group.enabled) {
            return Err(CliError::new(
                "INVALID_PARAMETER",
                format!("asset group is disabled: {}", disabled.group.name),
            )
            .into());
        }
        let profiles = self.list_profiles().await?;
        let profile = resolve_profile_ref(&profiles, profile_ref).map_err(anyhow::Error::new)?;
        let group_ids = groups
            .iter()
            .map(|detail| detail.group.id.clone())
            .collect::<Vec<_>>();
        let requested_summaries = groups
            .iter()
            .map(|detail| SkillGroupSummaryView {
                group_id: detail.group.id.clone(),
                group_name: detail.group.name.clone(),
                member_count: detail.members.len(),
            })
            .collect::<Vec<_>>();

        let preview_only = dry_run || !yes;
        let input = asset_service::skills::SkillGroupExclusiveMountInput {
            group_ids,
            profile_id: profile.id.clone(),
            mount_selected: true,
            dry_run: preview_only,
        };
        if preview_only {
            let preview = self
                .app_service
                .skills()
                .preview_skill_group_exclusive_mount(input)
                .await
                .context("failed to preview skill group switch")?;
            return Ok(build_switch_view(
                preview,
                &profile,
                &requested_summaries,
                None,
            ));
        }

        let result = self
            .app_service
            .skills()
            .apply_skill_group_exclusive_mount(input)
            .await
            .context("failed to apply skill group switch")?;
        let assets = self
            .app_service
            .skills()
            .list_raw_skill_assets()
            .await
            .context("failed to list raw skill assets")?;
        let sources = self
            .app_service
            .skills()
            .list_sources()
            .await
            .context("failed to list sources")?;
        let asset_by_id = assets
            .into_iter()
            .map(|asset| (asset.id.clone(), asset))
            .collect::<HashMap<_, _>>();
        let source_names = sources
            .into_iter()
            .map(|source| (source.id, source.name))
            .collect::<HashMap<_, _>>();
        Ok(build_switch_view(
            result.preview,
            &profile,
            &requested_summaries,
            Some(AppliedSwitchSnapshot {
                statuses: &result.statuses,
                errors: &result.errors,
                asset_by_id: &asset_by_id,
                source_names: &source_names,
            }),
        ))
    }
}

fn build_switch_view(
    preview: SkillGroupExclusiveMountPreview,
    profile: &TargetProfile,
    requested_summaries: &[SkillGroupSummaryView],
    applied: Option<AppliedSwitchSnapshot<'_>>,
) -> SkillGroupSwitchViewModel {
    let is_applied = applied.is_some();
    let (statuses, errors) = match applied {
        Some(snapshot) => {
            let rows = snapshot
                .statuses
                .iter()
                .map(|status| {
                    status_row(
                        status,
                        snapshot.asset_by_id.get(&status.asset_id),
                        snapshot.source_names,
                        &profile.name,
                    )
                })
                .collect::<Vec<_>>();
            let error_views = snapshot
                .errors
                .iter()
                .map(|error| SkillActionErrorView {
                    asset_id: error.asset_id.clone(),
                    asset_name: Some(error.name.clone()),
                    message: error.message.clone(),
                })
                .collect::<Vec<_>>();
            (rows, error_views)
        }
        None => (Vec::new(), Vec::new()),
    };
    let effective_group_ids = preview
        .group_ids
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    let groups = requested_summaries
        .iter()
        .filter(|summary| effective_group_ids.contains(summary.group_id.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let keep = preview
        .keep
        .iter()
        .map(|item| SkillGroupSwitchItemView {
            asset_id: item.asset_id.clone(),
            name: item.name.clone(),
        })
        .collect::<Vec<_>>();
    let mount = preview
        .mount
        .iter()
        .map(|item| SkillGroupSwitchItemView {
            asset_id: item.asset_id.clone(),
            name: item.name.clone(),
        })
        .collect::<Vec<_>>();
    let unmount = preview
        .unmount
        .iter()
        .map(|item| SkillGroupSwitchItemView {
            asset_id: item.asset_id.clone(),
            name: item.name.clone(),
        })
        .collect::<Vec<_>>();
    let skipped = preview
        .skipped
        .iter()
        .map(|item| SkillGroupSwitchSkippedView {
            asset_id: item.asset_id.clone(),
            name: item.name.clone(),
            reason: item.reason.clone(),
        })
        .collect::<Vec<_>>();
    let error_count = errors.len();
    SkillGroupSwitchViewModel {
        action: "group_switch".to_string(),
        dry_run: !is_applied,
        applied: is_applied,
        profile_id: profile.id.clone(),
        profile_name: profile.name.clone(),
        group_ids: preview.group_ids,
        groups,
        selected_skill_ids: preview.selected_skill_ids,
        keep,
        mount,
        unmount,
        skipped,
        keep_count: preview.keep_count,
        mount_count: preview.mount_count,
        unmount_count: preview.unmount_count,
        skipped_count: preview.skipped_count,
        statuses,
        errors,
        error_count,
    }
}

fn status_row(
    status: &AssetMountStatus,
    asset: Option<&Asset>,
    source_names: &HashMap<String, String>,
    profile_name: &str,
) -> SkillMountStatusRow {
    let skill_name = asset
        .map(|item| item.name.clone())
        .unwrap_or_else(|| status.asset_id.clone());
    let source_id = asset.map(|item| item.source_id.clone()).unwrap_or_default();
    let source_name = source_names
        .get(&source_id)
        .cloned()
        .unwrap_or_else(|| source_id.clone());
    SkillMountStatusRow::from_parts(status, skill_name, source_id, source_name, profile_name)
}
