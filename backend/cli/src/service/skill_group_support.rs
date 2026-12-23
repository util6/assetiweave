//! `aiwc skill group` 纯投影 / 解析 / 校验辅助函数（#468）。
#![allow(clippy::result_large_err)]

use super::skill_group::{SkillGroupRulesInput, SkillGroupRulesPatchInput};
use crate::error::CliError;
use crate::service::resolve::{
    resolve_skill_ref, resolve_source_ref, source_name_for, ResolvedSkillRef,
};
use crate::service::CliService;
use crate::view_models::skill_group::{
    SkillGroupDetailView, SkillGroupMemberView, SkillGroupMountCoverageView, SkillGroupRulesView,
};
use crate::view_models::skill_group_receipts::SkillRefSummaryView;
use anyhow::{Context, Result};
use asset_service::skills::detect_asset_name_conflicts;
use asset_service::skills::{
    Asset, AssetGroupDetail, AssetGroupMemberOrigin, AssetGroupRules, AssetMount, CatalogAsset,
    Source, TargetProfile,
};
use std::collections::{HashMap, HashSet};

pub(super) fn parse_members_stdin_text(raw: &str) -> Result<Vec<String>, CliError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        let items: Vec<String> = serde_json::from_str(trimmed).map_err(|err| {
            CliError::new(
                "INVALID_PARAMETER",
                format!("invalid --members-stdin JSON array: {err}"),
            )
            .with_hint("pass a JSON array of strings or one skill reference per line")
        })?;
        return Ok(dedupe_trimmed(items));
    }
    Ok(dedupe_trimmed(
        trimmed.lines().map(str::to_string).collect::<Vec<_>>(),
    ))
}

pub(super) struct SkillGroupSnapshot {
    pub(super) catalog_assets: Vec<CatalogAsset>,
    pub(super) raw_assets: Vec<Asset>,
    pub(super) sources: Vec<Source>,
}

pub(super) async fn load_skill_snapshot(service: &CliService) -> Result<SkillGroupSnapshot> {
    let catalog_assets = service
        .app_service
        .skills()
        .list_skills()
        .await
        .context("failed to list skills")?;
    let raw_assets = service
        .app_service
        .skills()
        .list_raw_skill_assets()
        .await
        .context("failed to list raw skill assets")?;
    let sources = service
        .app_service
        .skills()
        .list_sources()
        .await
        .context("failed to list sources")?;
    Ok(SkillGroupSnapshot {
        catalog_assets,
        raw_assets,
        sources,
    })
}

pub(super) async fn load_groups(service: &CliService) -> Result<Vec<AssetGroupDetail>> {
    service
        .app_service
        .skills()
        .list_skill_groups()
        .await
        .context("failed to list skill groups")
}

pub(super) fn validate_group_name(name: &str) -> Result<String, CliError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(
            CliError::new("INVALID_PARAMETER", "skill group name is required")
                .with_hint("pass --name <NAME>"),
        );
    }
    Ok(trimmed.to_string())
}

pub(super) fn validate_group_color(color: &str) -> Result<String, CliError> {
    let trimmed = color.trim();
    if trimmed.is_empty() {
        return Err(
            CliError::new("INVALID_PARAMETER", "skill group color is required")
                .with_hint("pass a non-empty hex or CSS color"),
        );
    }
    Ok(trimmed.to_string())
}

pub(super) fn normalize_description(description: Option<String>) -> Option<String> {
    description
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(super) fn dedupe_trimmed<I: IntoIterator<Item = String>>(items: I) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        if seen.insert(trimmed.to_string()) {
            deduped.push(trimmed.to_string());
        }
    }
    deduped
}

pub(super) fn empty_member_refs_error(operation: &str) -> CliError {
    CliError::new(
        "INVALID_PARAMETER",
        format!("no skill references resolved for member {operation}"),
    )
    .with_hint("pass <SKILL_REF>... and/or --members-stdin with at least one non-empty reference")
}

fn resolve_source_ids(references: &[String], sources: &[Source]) -> Result<Vec<String>, CliError> {
    let mut source_ids = Vec::new();
    let mut seen = HashSet::new();
    for reference in references {
        let needle = reference.trim();
        if needle.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "source reference cannot be empty")
                    .with_hint("pass a non-empty source ID or name"),
            );
        }
        let source = resolve_source_ref(sources, needle)?;
        if seen.insert(source.id.clone()) {
            source_ids.push(source.id);
        }
    }
    Ok(source_ids)
}

fn normalize_name_contains(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

pub(super) fn resolve_rules(
    input: &SkillGroupRulesInput,
    sources: &[Source],
) -> Result<AssetGroupRules, CliError> {
    Ok(AssetGroupRules {
        source_ids: resolve_source_ids(&input.source_refs, sources)?,
        relative_path_globs: dedupe_trimmed(input.globs.clone()),
        name_contains: normalize_name_contains(input.name_contains.as_deref()),
    })
}

pub(super) fn resolve_rules_patch(
    existing: &AssetGroupRules,
    patch: &SkillGroupRulesPatchInput,
    sources: &[Source],
) -> Result<AssetGroupRules, CliError> {
    if patch.clear {
        return Ok(AssetGroupRules {
            source_ids: Vec::new(),
            relative_path_globs: Vec::new(),
            name_contains: None,
        });
    }
    let mut rules = existing.clone();
    if let Some(source_refs) = &patch.source_refs {
        rules.source_ids = resolve_source_ids(source_refs, sources)?;
    }
    if let Some(globs) = &patch.globs {
        rules.relative_path_globs = dedupe_trimmed(globs.clone());
    }
    if let Some(name_contains) = &patch.name_contains {
        rules.name_contains = normalize_name_contains(Some(name_contains));
    }
    Ok(rules)
}

pub(super) fn resolve_member_refs(
    assets: &[CatalogAsset],
    sources: &[Source],
    refs: &[String],
    stdin_text: Option<&str>,
) -> Result<Vec<ResolvedSkillRef>, CliError> {
    let mut raw_refs = refs.to_vec();
    if let Some(text) = stdin_text {
        raw_refs.extend(parse_members_stdin_text(text)?);
    }
    let mut seen = HashSet::new();
    let mut resolved = Vec::new();
    for reference in dedupe_trimmed(raw_refs) {
        let item = resolve_skill_ref(assets, sources, &reference)?;
        if seen.insert(item.asset.asset.id.clone()) {
            resolved.push(item);
        }
    }
    Ok(resolved)
}

pub(super) fn skill_ref_summary(item: &ResolvedSkillRef) -> SkillRefSummaryView {
    SkillRefSummaryView {
        asset_id: item.asset.asset.id.clone(),
        name: item.asset.asset.name.clone(),
        source_id: item.asset.asset.source_id.clone(),
        source_name: item.source_name.clone(),
    }
}

pub(super) fn summary_for_asset_id(
    snapshot: &SkillGroupSnapshot,
    asset_id: &str,
) -> SkillRefSummaryView {
    if let Some(item) = snapshot
        .catalog_assets
        .iter()
        .find(|item| item.asset.id == asset_id)
    {
        return SkillRefSummaryView {
            asset_id: item.asset.id.clone(),
            name: item.asset.name.clone(),
            source_id: item.asset.source_id.clone(),
            source_name: source_name_for(&snapshot.sources, &item.asset.source_id),
        };
    }
    if let Some(asset) = snapshot
        .raw_assets
        .iter()
        .find(|asset| asset.id == asset_id)
    {
        return SkillRefSummaryView {
            asset_id: asset.id.clone(),
            name: asset.name.clone(),
            source_id: asset.source_id.clone(),
            source_name: source_name_for(&snapshot.sources, &asset.source_id),
        };
    }
    SkillRefSummaryView {
        asset_id: asset_id.to_string(),
        name: asset_id.to_string(),
        source_id: String::new(),
        source_name: "—".to_string(),
    }
}

pub(super) fn build_detail_view(
    detail: &AssetGroupDetail,
    snapshot: &SkillGroupSnapshot,
) -> SkillGroupDetailView {
    let catalog_by_id = snapshot
        .catalog_assets
        .iter()
        .map(|item| (item.asset.id.as_str(), item))
        .collect::<HashMap<_, _>>();
    let raw_by_id = snapshot
        .raw_assets
        .iter()
        .map(|asset| (asset.id.as_str(), asset))
        .collect::<HashMap<_, _>>();
    let mut member_assets = Vec::with_capacity(detail.members.len());
    let members = detail
        .members
        .iter()
        .map(|member| {
            let origin = match member.origin {
                AssetGroupMemberOrigin::Manual => "manual",
                AssetGroupMemberOrigin::Rule => "rule",
                AssetGroupMemberOrigin::ManualAndRule => "manual_and_rule",
            };
            if let Some(item) = catalog_by_id.get(member.asset_id.as_str()).copied() {
                member_assets.push(item.asset.clone());
                SkillGroupMemberView {
                    asset_id: member.asset_id.clone(),
                    name: item.asset.name.clone(),
                    origin: origin.to_string(),
                    source_id: item.asset.source_id.clone(),
                    source_name: source_name_for(&snapshot.sources, &item.asset.source_id),
                    description: item.asset.description.clone(),
                    display_path: item.display_path.clone(),
                }
            } else if let Some(asset) = raw_by_id.get(member.asset_id.as_str()).copied() {
                member_assets.push(asset.clone());
                SkillGroupMemberView {
                    asset_id: member.asset_id.clone(),
                    name: asset.name.clone(),
                    origin: origin.to_string(),
                    source_id: asset.source_id.clone(),
                    source_name: source_name_for(&snapshot.sources, &asset.source_id),
                    description: asset.description.clone(),
                    display_path: asset.relative_path.clone(),
                }
            } else {
                SkillGroupMemberView {
                    asset_id: member.asset_id.clone(),
                    name: member.asset_id.clone(),
                    origin: origin.to_string(),
                    source_id: String::new(),
                    source_name: "—".to_string(),
                    description: None,
                    display_path: String::new(),
                }
            }
        })
        .collect::<Vec<_>>();
    let manual_member_count = members
        .iter()
        .filter(|member| member.origin == "manual" || member.origin == "manual_and_rule")
        .count();
    let rule_member_count = members
        .iter()
        .filter(|member| member.origin == "rule")
        .count();
    let name_conflicts = detect_asset_name_conflicts(&member_assets, &snapshot.sources);
    SkillGroupDetailView {
        id: detail.group.id.clone(),
        name: detail.group.name.clone(),
        description: detail.group.description.clone(),
        color: detail.group.color.clone(),
        enabled: detail.group.enabled,
        rules: SkillGroupRulesView {
            source_ids: detail.group.rules.source_ids.clone(),
            relative_path_globs: detail.group.rules.relative_path_globs.clone(),
            name_contains: detail.group.rules.name_contains.clone(),
        },
        manual_asset_ids: detail.manual_asset_ids.clone(),
        member_count: members.len(),
        manual_member_count,
        rule_member_count,
        members,
        name_conflicts,
    }
}

pub(super) fn build_mount_coverage(
    detail: &AssetGroupDetail,
    profile: &TargetProfile,
    mounts: &[AssetMount],
) -> SkillGroupMountCoverageView {
    let enabled_mount_ids = mounts
        .iter()
        .filter(|mount| mount.enabled && mount.profile_id == profile.id)
        .map(|mount| mount.asset_id.as_str())
        .collect::<HashSet<_>>();
    let mut mounted_asset_ids = Vec::new();
    let mut unmounted_asset_ids = Vec::new();
    for member in &detail.members {
        if enabled_mount_ids.contains(member.asset_id.as_str()) {
            mounted_asset_ids.push(member.asset_id.clone());
        } else {
            unmounted_asset_ids.push(member.asset_id.clone());
        }
    }
    SkillGroupMountCoverageView {
        profile_id: profile.id.clone(),
        profile_name: profile.name.clone(),
        member_count: detail.members.len(),
        mounted_count: mounted_asset_ids.len(),
        unmounted_count: unmounted_asset_ids.len(),
        mounted_asset_ids,
        unmounted_asset_ids,
    }
}

#[cfg(test)]
#[path = "skill_group_support_tests.rs"]
mod tests;
