//! `aiwc skill group` 生命周期与成员编排的 CLI 服务层（#468）。
//!
//! 所有写操作真实通过进程内 `AppService` 落盘（不直接触碰 SQLite 或软链接），
//! 引用解析复用 `service::resolve`，同名冲突检测复用 `asset_core` 共享规则
//! [`detect_asset_name_conflicts`]，状态修订由 `AppService` 仓储事务推进。
#![allow(clippy::result_large_err)]

use crate::error::CliError;
use crate::service::resolve::resolve_group_ref;
use crate::service::resolve::resolve_profile_ref;
use crate::service::skill_group_support::{
    build_detail_view, build_mount_coverage, empty_member_refs_error, load_groups,
    load_skill_snapshot, normalize_description, resolve_member_refs, resolve_rules,
    resolve_rules_patch, skill_ref_summary, summary_for_asset_id, validate_group_color,
    validate_group_name,
};
use crate::service::CliService;
use crate::view_models::skill_group::{
    SkillGroupDetailView, SkillGroupListRow, SkillGroupListViewModel,
};
use crate::view_models::skill_group_receipts::{
    SkillGroupDeleteViewModel, SkillGroupMemberAddViewModel, SkillGroupMemberRemoveViewModel,
    SkillGroupMemberSetViewModel, SkillGroupWriteViewModel,
};
use anyhow::{Context, Result};
use asset_service::skills::AssetGroupInput;
use std::collections::HashSet;

/// 动态规则输入（引用尚未解析）。
#[derive(Debug, Clone, Default)]
pub struct SkillGroupRulesInput {
    pub source_refs: Vec<String>,
    pub globs: Vec<String>,
    pub name_contains: Option<String>,
}

/// `group create` 服务输入。
#[derive(Debug, Clone)]
pub struct SkillGroupCreateInput {
    pub name: String,
    pub description: Option<String>,
    pub color: Option<String>,
    pub enabled: Option<bool>,
    pub rules: SkillGroupRulesInput,
    pub members: Vec<String>,
    /// `Some(text)` 当且仅当显式传入 `--members-stdin`。
    pub members_stdin: Option<String>,
}

/// `group update` 动态规则的部分更新（未提供的字段保持原值）。
#[derive(Debug, Clone, Default)]
pub struct SkillGroupRulesPatchInput {
    /// `--clear-rules`：清空全部动态规则。
    pub clear: bool,
    /// `--source`：仅替换 `source_ids`。
    pub source_refs: Option<Vec<String>>,
    /// `--glob`：仅替换 `relative_path_globs`。
    pub globs: Option<Vec<String>>,
    /// `--name-contains`：仅替换 `name_contains`。
    pub name_contains: Option<String>,
}

/// `group update` 服务输入（`None` 字段保持原值）。
#[derive(Debug, Clone)]
pub struct SkillGroupUpdateInput {
    pub group_ref: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub color: Option<String>,
    pub enabled: Option<bool>,
    pub rules: Option<SkillGroupRulesPatchInput>,
}

/// `group member add` 服务输入。
#[derive(Debug, Clone)]
pub struct SkillGroupMemberAddInput {
    pub group_ref: String,
    pub refs: Vec<String>,
    pub stdin_text: Option<String>,
}

/// `group member remove` 服务输入。
#[derive(Debug, Clone)]
pub struct SkillGroupMemberRemoveInput {
    pub group_ref: String,
    pub refs: Vec<String>,
    pub stdin_text: Option<String>,
}

/// `group member set` 服务输入。
#[derive(Debug, Clone)]
pub struct SkillGroupMemberSetInput {
    pub group_ref: String,
    pub refs: Vec<String>,
    pub stdin_text: Option<String>,
    pub clear: bool,
}

impl CliService {
    /// `aiwc skill group list [--profile <PROFILE_REF>]`。
    pub async fn list_skill_group_views(
        &self,
        profile_ref: Option<&str>,
    ) -> Result<SkillGroupListViewModel> {
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let coverage = match profile_ref {
            Some(reference) => {
                let profiles = self.list_profiles().await?;
                let profile =
                    resolve_profile_ref(&profiles, reference).map_err(anyhow::Error::new)?;
                let mounts = self
                    .app_service
                    .skills()
                    .list_asset_mounts(None)
                    .await
                    .context("failed to list asset mounts")?;
                Some((profile, mounts))
            }
            None => None,
        };
        let mut rows = groups
            .iter()
            .map(|detail| {
                let view = build_detail_view(detail, &snapshot);
                let mount_coverage = coverage
                    .as_ref()
                    .map(|(profile, mounts)| build_mount_coverage(detail, profile, mounts));
                SkillGroupListRow {
                    id: view.id,
                    name: view.name,
                    description: view.description,
                    color: view.color,
                    enabled: view.enabled,
                    manual_member_count: view.manual_member_count,
                    rule_member_count: view.rule_member_count,
                    member_count: view.member_count,
                    mount_coverage,
                }
            })
            .collect::<Vec<_>>();
        rows.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(SkillGroupListViewModel { rows })
    }

    /// `aiwc skill group show <GROUP_REF>` / `group member list <GROUP_REF>`。
    pub async fn show_skill_group_view(&self, group_ref: &str) -> Result<SkillGroupDetailView> {
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let detail = resolve_group_ref(&groups, group_ref).map_err(anyhow::Error::new)?;
        Ok(build_detail_view(&detail, &snapshot))
    }

    /// `aiwc skill group create ...`：一步落盘分组、规则与初始手动成员。
    pub async fn create_skill_group_view(
        &self,
        input: SkillGroupCreateInput,
    ) -> Result<SkillGroupWriteViewModel> {
        let name = validate_group_name(&input.name)?;
        let color = input
            .color
            .as_deref()
            .map(validate_group_color)
            .transpose()?;
        let snapshot = load_skill_snapshot(self).await?;
        let rules = resolve_rules(&input.rules, &snapshot.sources)?;
        let member_inputs_provided = !input.members.is_empty() || input.members_stdin.is_some();
        let resolved_members = resolve_member_refs(
            &snapshot.catalog_assets,
            &snapshot.sources,
            &input.members,
            input.members_stdin.as_deref(),
        )?;
        if member_inputs_provided && resolved_members.is_empty() {
            return Err(CliError::new(
                "INVALID_PARAMETER",
                "no skill members resolved from --member/--members-stdin",
            )
            .with_hint(
                "pass at least one valid skill reference, or omit member flags to create an empty group",
            )
            .into());
        }
        let group_input = AssetGroupInput {
            id: None,
            name,
            description: normalize_description(input.description),
            color,
            display_icon: None,
            icon_svg: None,
            enabled: input.enabled,
            sort_order: None,
            rules: Some(rules),
        };
        let member_ids = resolved_members
            .iter()
            .map(|item| item.asset.asset.id.clone())
            .collect::<Vec<_>>();
        let detail = self
            .app_service
            .skills()
            .create_skill_group_with_members(group_input, member_ids)
            .await
            .context("failed to create skill group")?;
        let view = build_detail_view(&detail, &snapshot);
        let name_conflicts = view.name_conflicts.clone();
        Ok(SkillGroupWriteViewModel {
            operation: "create".to_string(),
            group: view,
            name_conflicts,
        })
    }

    /// `aiwc skill group update <GROUP_REF>`：仅覆盖显式提供的字段与规则。
    pub async fn update_skill_group_view(
        &self,
        input: SkillGroupUpdateInput,
    ) -> Result<SkillGroupWriteViewModel> {
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let detail = resolve_group_ref(&groups, &input.group_ref).map_err(anyhow::Error::new)?;
        let mut group = detail.group;
        if let Some(name) = input.name.as_deref() {
            group.name = validate_group_name(name)?;
        }
        if let Some(description) = input.description.as_deref() {
            group.description = normalize_description(Some(description.to_string()));
        }
        if let Some(color) = input.color.as_deref() {
            group.color = validate_group_color(color)?;
        }
        if let Some(enabled) = input.enabled {
            group.enabled = enabled;
        }
        if let Some(patch) = input.rules.as_ref() {
            group.rules = resolve_rules_patch(&group.rules, patch, &snapshot.sources)?;
        }
        let updated = self
            .app_service
            .skills()
            .update_skill_group(group)
            .await
            .context("failed to update skill group")?;
        let view = build_detail_view(&updated, &snapshot);
        let name_conflicts = view.name_conflicts.clone();
        Ok(SkillGroupWriteViewModel {
            operation: "update".to_string(),
            group: view,
            name_conflicts,
        })
    }

    /// `aiwc skill group delete <GROUP_REF>`：`--dry-run` 只读预览（零副作用），
    /// 裸调用未带 `--yes` 且未带 `--dry-run` 时校验失败，仅显式 `--yes` 持久删除。
    pub async fn delete_skill_group_view(
        &self,
        group_ref: &str,
        dry_run: bool,
        yes: bool,
    ) -> Result<SkillGroupDeleteViewModel> {
        if !dry_run && !yes {
            return Err(
                CliError::new("INVALID_PARAMETER", "skill group delete requires --yes")
                    .with_hint("re-run with --yes to delete, or add --dry-run to preview")
                    .into(),
            );
        }
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let detail = resolve_group_ref(&groups, group_ref).map_err(anyhow::Error::new)?;
        let view = build_detail_view(&detail, &snapshot);
        if dry_run {
            return Ok(SkillGroupDeleteViewModel {
                dry_run: true,
                deleted: false,
                group: view,
            });
        }
        self.app_service
            .skills()
            .delete_skill_group(detail.group.id)
            .await
            .context("failed to delete skill group")?;
        Ok(SkillGroupDeleteViewModel {
            dry_run: false,
            deleted: true,
            group: view,
        })
    }

    /// `aiwc skill group member add <GROUP_REF> <SKILL_REF>...`。
    pub async fn add_skill_group_members_view(
        &self,
        input: SkillGroupMemberAddInput,
    ) -> Result<SkillGroupMemberAddViewModel> {
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let detail = resolve_group_ref(&groups, &input.group_ref).map_err(anyhow::Error::new)?;
        let resolved = resolve_member_refs(
            &snapshot.catalog_assets,
            &snapshot.sources,
            &input.refs,
            input.stdin_text.as_deref(),
        )?;
        if resolved.is_empty() {
            return Err(empty_member_refs_error("add").into());
        }
        let existing = detail
            .manual_asset_ids
            .iter()
            .cloned()
            .collect::<HashSet<_>>();
        let mut added = Vec::new();
        let mut already_present = Vec::new();
        let mut new_manual_ids = detail.manual_asset_ids.clone();
        for item in &resolved {
            let summary = skill_ref_summary(item);
            if existing.contains(&summary.asset_id) {
                already_present.push(summary);
            } else {
                new_manual_ids.push(summary.asset_id.clone());
                added.push(summary);
            }
        }
        let detail_after = if added.is_empty() {
            detail.clone()
        } else {
            self.app_service
                .skills()
                .set_skill_group_manual_members(detail.group.id.clone(), new_manual_ids)
                .await
                .context("failed to add skill group members")?
        };
        let name_conflicts = build_detail_view(&detail_after, &snapshot).name_conflicts;
        Ok(SkillGroupMemberAddViewModel {
            group_id: detail.group.id,
            added,
            already_present,
            name_conflicts,
        })
    }

    /// `aiwc skill group member remove <GROUP_REF> <SKILL_REF>...`。
    pub async fn remove_skill_group_members_view(
        &self,
        input: SkillGroupMemberRemoveInput,
    ) -> Result<SkillGroupMemberRemoveViewModel> {
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let detail = resolve_group_ref(&groups, &input.group_ref).map_err(anyhow::Error::new)?;
        let resolved = resolve_member_refs(
            &snapshot.catalog_assets,
            &snapshot.sources,
            &input.refs,
            input.stdin_text.as_deref(),
        )?;
        if resolved.is_empty() {
            return Err(empty_member_refs_error("remove").into());
        }
        let existing = detail
            .manual_asset_ids
            .iter()
            .cloned()
            .collect::<HashSet<_>>();
        let mut removed = Vec::new();
        let mut not_present = Vec::new();
        let mut removed_ids = HashSet::new();
        for item in &resolved {
            let summary = skill_ref_summary(item);
            if existing.contains(&summary.asset_id) {
                removed_ids.insert(summary.asset_id.clone());
                removed.push(summary);
            } else {
                not_present.push(summary);
            }
        }
        let detail_after = if removed.is_empty() {
            detail.clone()
        } else {
            let remaining = detail
                .manual_asset_ids
                .iter()
                .filter(|asset_id| !removed_ids.contains(*asset_id))
                .cloned()
                .collect::<Vec<_>>();
            self.app_service
                .skills()
                .set_skill_group_manual_members(detail.group.id.clone(), remaining)
                .await
                .context("failed to remove skill group members")?
        };
        let name_conflicts = build_detail_view(&detail_after, &snapshot).name_conflicts;
        Ok(SkillGroupMemberRemoveViewModel {
            group_id: detail.group.id,
            removed,
            not_present,
            name_conflicts,
        })
    }

    /// `aiwc skill group member set <GROUP_REF> <SKILL_REF>... [--clear]`。
    pub async fn set_skill_group_members_view(
        &self,
        input: SkillGroupMemberSetInput,
    ) -> Result<SkillGroupMemberSetViewModel> {
        let stdin_provided = input
            .stdin_text
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty());
        if input.clear && (!input.refs.is_empty() || stdin_provided) {
            return Err(CliError::new(
                "INVALID_PARAMETER",
                "cannot combine --clear with explicit skill references or --members-stdin",
            )
            .with_hint("omit SKILL_REF and --members-stdin when clearing all manual members")
            .into());
        }
        let snapshot = load_skill_snapshot(self).await?;
        let groups = load_groups(self).await?;
        let detail = resolve_group_ref(&groups, &input.group_ref).map_err(anyhow::Error::new)?;
        let resolved = resolve_member_refs(
            &snapshot.catalog_assets,
            &snapshot.sources,
            &input.refs,
            input.stdin_text.as_deref(),
        )?;
        if resolved.is_empty() && !input.clear {
            return Err(CliError::new(
                "INVALID_PARAMETER",
                "no skill references resolved for member set",
            )
            .with_hint(
                "pass <SKILL_REF>... / --members-stdin, or --clear to clear all manual members",
            )
            .into());
        }
        let existing = detail
            .manual_asset_ids
            .iter()
            .cloned()
            .collect::<HashSet<_>>();
        let input_ids = resolved
            .iter()
            .map(|item| item.asset.asset.id.clone())
            .collect::<Vec<_>>();
        let input_set = input_ids.iter().cloned().collect::<HashSet<_>>();
        let added = resolved
            .iter()
            .filter(|item| !existing.contains(&item.asset.asset.id))
            .map(skill_ref_summary)
            .collect::<Vec<_>>();
        let unchanged = resolved
            .iter()
            .filter(|item| existing.contains(&item.asset.asset.id))
            .map(skill_ref_summary)
            .collect::<Vec<_>>();
        let removed = detail
            .manual_asset_ids
            .iter()
            .filter(|asset_id| !input_set.contains(*asset_id))
            .map(|asset_id| summary_for_asset_id(&snapshot, asset_id))
            .collect::<Vec<_>>();
        let updated = self
            .app_service
            .skills()
            .set_skill_group_manual_members(detail.group.id.clone(), input_ids)
            .await
            .context("failed to set skill group members")?;
        let name_conflicts = build_detail_view(&updated, &snapshot).name_conflicts;
        Ok(SkillGroupMemberSetViewModel {
            group_id: detail.group.id,
            added,
            removed,
            unchanged,
            name_conflicts,
        })
    }
}
