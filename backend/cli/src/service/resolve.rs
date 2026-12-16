//! CLI 编排层统一引用解析器（Skill / Asset Group / Source / Profile）。
//!
//! 纯函数实现，只消费 `AppService` 已加载的只读快照，绝不触碰 SQLite 或文件系统。
//! 优先顺序与歧义报错契约集中在 [`resolve_skill_ref`]、[`resolve_group_ref`]、
//! [`resolve_source_ref`] 与 [`resolve_profile_ref`]，供 T03/T04/T05 复用。
//!
//! `CliError` 是 CLI 的稳定错误契约（含 code / message / hint / details）；引用解析
//! 统一直接返回它而不再包一层 `Box`，避免每个返回点与调用方重复解包。
#![allow(clippy::result_large_err)]

use crate::error::CliError;
use asset_core::domain::{AppKind, AssetGroupDetail, CatalogAsset, Source, TargetProfile};
use serde_json::json;

const SKILL_PREFIX_MIN_LEN: usize = 6;

/// Skill 引用解析结果：资产快照与所属来源名称。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSkillRef {
    pub asset: CatalogAsset,
    pub source_name: String,
}

/// `AppKind` 的稳定 snake_case 标签（与 serde 序列化名一致）。
pub fn app_kind_label(kind: AppKind) -> &'static str {
    match kind {
        AppKind::Codex => "codex",
        AppKind::Claude => "claude",
        AppKind::Cursor => "cursor",
        AppKind::OpenCode => "opencode",
        AppKind::Gemini => "gemini",
        AppKind::Antigravity => "antigravity",
        AppKind::OpenClaw => "openclaw",
        AppKind::Kiro => "kiro",
        AppKind::Zcode => "zcode",
        AppKind::Qoder => "qoder",
        AppKind::Hermes => "hermes",
        AppKind::Codebuddy => "codebuddy",
        AppKind::Workbuddy => "workbuddy",
        AppKind::Custom => "custom",
    }
}

/// 按 `source_id` 查来源名称；找不到时退回 `source_id`，保证输出永不缺失。
pub fn source_name_for(sources: &[Source], source_id: &str) -> String {
    sources
        .iter()
        .find(|source| source.id == source_id)
        .map(|source| source.name.clone())
        .unwrap_or_else(|| source_id.to_string())
}

/// 解析 Skill 引用：精确 `asset_id` → 唯一 `asset_id` 前缀（长度 ≥ 6）→
/// `source:name`（来源 ID 或不区分大小写的来源名 + Skill 名）→ 唯一裸名称。
pub fn resolve_skill_ref(
    assets: &[CatalogAsset],
    sources: &[Source],
    reference: &str,
) -> Result<ResolvedSkillRef, CliError> {
    let needle = reference.trim();
    if needle.is_empty() {
        return Err(CliError::new(
            "INVALID_PARAMETER",
            "skill reference is required",
        ));
    }

    // 1. 精确 asset_id。
    if let Some(asset) = assets.iter().find(|asset| asset.asset.id == needle) {
        return Ok(resolved_skill(asset, sources));
    }

    // 2. 唯一 asset_id 前缀（至少 6 位）。
    if needle.len() >= SKILL_PREFIX_MIN_LEN {
        let matches = assets
            .iter()
            .filter(|asset| asset.asset.id.starts_with(needle))
            .collect::<Vec<_>>();
        match matches.as_slice() {
            [asset] => return Ok(resolved_skill(asset, sources)),
            [] => {}
            _ => return Err(ambiguous_skill_error(needle, &matches, sources, "prefix")),
        }
    }

    // 3. source:name 限定语法。
    if let Some((source_ref, skill_name)) = needle.split_once(':') {
        let source_ref = source_ref.trim();
        let skill_name = skill_name.trim();
        if source_ref.is_empty() || skill_name.is_empty() {
            return Err(CliError::new(
                "INVALID_PARAMETER",
                format!("invalid source:name skill reference: {needle}"),
            ));
        }
        let source = resolve_source_ref(sources, source_ref)?;
        let in_source = assets
            .iter()
            .filter(|asset| asset.asset.source_id == source.id)
            .collect::<Vec<_>>();
        let exact = in_source
            .iter()
            .copied()
            .filter(|asset| asset.asset.name == skill_name)
            .collect::<Vec<_>>();
        if exact.len() == 1 {
            return Ok(resolved_skill(exact[0], sources));
        }
        if exact.len() > 1 {
            return Err(ambiguous_skill_error(
                needle,
                &exact,
                sources,
                "source:name",
            ));
        }
        let ci = in_source
            .iter()
            .copied()
            .filter(|asset| asset.asset.name.eq_ignore_ascii_case(skill_name))
            .collect::<Vec<_>>();
        match ci.as_slice() {
            [asset] => return Ok(resolved_skill(asset, sources)),
            [] => {
                return Err(CliError::new(
                    "SKILL_NOT_FOUND",
                    format!("Skill not found: {skill_name} (source: {})", source.name),
                )
                .with_hint("run 'aiwc skill list'"));
            }
            _ => return Err(ambiguous_skill_error(needle, &ci, sources, "source:name")),
        }
    }

    // 4. 裸名称：精确匹配优先，其次不区分大小写。
    let exact = assets
        .iter()
        .filter(|asset| asset.asset.name == needle)
        .collect::<Vec<_>>();
    match exact.as_slice() {
        [asset] => return Ok(resolved_skill(asset, sources)),
        [] => {}
        _ => return Err(ambiguous_skill_error(needle, &exact, sources, "name")),
    }
    let ci = assets
        .iter()
        .filter(|asset| asset.asset.name.eq_ignore_ascii_case(needle))
        .collect::<Vec<_>>();
    match ci.as_slice() {
        [asset] => Ok(resolved_skill(asset, sources)),
        [] => Err(
            CliError::new("SKILL_NOT_FOUND", format!("Skill not found: {needle}"))
                .with_hint("run 'aiwc skill list'"),
        ),
        _ => Err(ambiguous_skill_error(needle, &ci, sources, "name")),
    }
}

/// 解析资产分组引用：精确分组 ID → 不区分大小写的唯一分组名称。
pub fn resolve_group_ref(
    groups: &[AssetGroupDetail],
    reference: &str,
) -> Result<AssetGroupDetail, CliError> {
    let needle = reference.trim();
    if needle.is_empty() {
        return Err(CliError::new(
            "INVALID_PARAMETER",
            "group reference is required",
        ));
    }
    if let Some(group) = groups.iter().find(|detail| detail.group.id == needle) {
        return Ok(group.clone());
    }
    let matches = groups
        .iter()
        .filter(|detail| detail.group.name.eq_ignore_ascii_case(needle))
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [group] => Ok((*group).clone()),
        [] => Err(CliError::new(
            "GROUP_NOT_FOUND",
            format!("Skill group not found: {needle}"),
        )
        .with_hint("run 'aiwc skill group list'")),
        _ => {
            let mut sorted = matches.clone();
            sorted.sort_by(|left, right| left.group.id.cmp(&right.group.id));
            let candidates = sorted
                .iter()
                .map(|detail| {
                    json!({
                        "group_id": detail.group.id,
                        "name": detail.group.name,
                    })
                })
                .collect::<Vec<_>>();
            let listing = sorted
                .iter()
                .map(|detail| format!("{} ({})", detail.group.name, detail.group.id))
                .collect::<Vec<_>>()
                .join(", ");
            Err(CliError::new(
                "AMBIGUOUS_GROUP_REF",
                format!(
                    "ambiguous skill group reference '{needle}': {} candidates: {listing}",
                    sorted.len()
                ),
            )
            .with_hint("use the full group ID to disambiguate")
            .with_details(json!({ "ref": needle, "candidates": candidates })))
        }
    }
}

/// 解析来源引用：精确来源 ID → 不区分大小写的唯一来源名称。
pub fn resolve_source_ref(sources: &[Source], reference: &str) -> Result<Source, CliError> {
    let needle = reference.trim();
    if needle.is_empty() {
        return Err(CliError::new(
            "INVALID_PARAMETER",
            "source reference is required",
        ));
    }
    if let Some(source) = sources.iter().find(|source| source.id == needle) {
        return Ok(source.clone());
    }
    let matches = sources
        .iter()
        .filter(|source| source.name.eq_ignore_ascii_case(needle))
        .collect::<Vec<_>>();
    match matches.as_slice() {
        [source] => Ok((*source).clone()),
        [] => Err(
            CliError::new("SOURCE_NOT_FOUND", format!("Source not found: {needle}"))
                .with_hint("run 'aiwc source list'"),
        ),
        _ => {
            let mut sorted = matches.clone();
            sorted.sort_by(|left, right| left.id.cmp(&right.id));
            let candidates = sorted
                .iter()
                .map(|source| json!({ "source_id": source.id, "name": source.name }))
                .collect::<Vec<_>>();
            let listing = sorted
                .iter()
                .map(|source| format!("{} ({})", source.name, source.id))
                .collect::<Vec<_>>()
                .join(", ");
            Err(CliError::new(
                "AMBIGUOUS_SOURCE_REF",
                format!(
                    "ambiguous source reference '{needle}': {} candidates: {listing}",
                    sorted.len()
                ),
            )
            .with_hint("use the full source ID to disambiguate")
            .with_details(json!({ "ref": needle, "candidates": candidates })))
        }
    }
}

/// 解析目标 Profile 引用：精确 Profile ID → 唯一 `app_kind` 或不区分大小写的名称。
pub fn resolve_profile_ref(
    profiles: &[TargetProfile],
    reference: &str,
) -> Result<TargetProfile, CliError> {
    let needle = reference.trim();
    if needle.is_empty() {
        return Err(CliError::new(
            "INVALID_PARAMETER",
            "profile reference is required",
        ));
    }
    if let Some(profile) = profiles.iter().find(|profile| profile.id == needle) {
        return Ok(profile.clone());
    }
    let mut matched = std::collections::BTreeMap::<String, &TargetProfile>::new();
    for profile in profiles {
        let app_kind_match = profile
            .app_kind
            .map(|kind| app_kind_label(kind).eq_ignore_ascii_case(needle))
            .unwrap_or(false);
        let name_match = profile.name.eq_ignore_ascii_case(needle);
        if app_kind_match || name_match {
            matched.insert(profile.id.clone(), profile);
        }
    }
    match matched.len() {
        0 => Err(
            CliError::new("PROFILE_NOT_FOUND", format!("Profile not found: {needle}"))
                .with_hint("run 'aiwc profile list'"),
        ),
        1 => Ok(matched.into_values().next().expect("one match").clone()),
        _ => {
            let entries = matched.values().collect::<Vec<_>>();
            let candidates = entries
                .iter()
                .map(|profile| {
                    json!({
                        "profile_id": profile.id,
                        "name": profile.name,
                        "app_kind": profile.app_kind.map(app_kind_label),
                    })
                })
                .collect::<Vec<_>>();
            let listing = entries
                .iter()
                .map(|profile| {
                    let app_kind = profile.app_kind.map(app_kind_label).unwrap_or("custom");
                    format!("{} ({}, {})", profile.name, profile.id, app_kind)
                })
                .collect::<Vec<_>>()
                .join(", ");
            Err(CliError::new(
                "AMBIGUOUS_PROFILE_REF",
                format!(
                    "ambiguous profile reference '{needle}': {} candidates: {listing}",
                    entries.len()
                ),
            )
            .with_hint("use the full profile ID to disambiguate")
            .with_details(json!({ "ref": needle, "candidates": candidates })))
        }
    }
}

fn resolved_skill(asset: &CatalogAsset, sources: &[Source]) -> ResolvedSkillRef {
    ResolvedSkillRef {
        asset: asset.clone(),
        source_name: source_name_for(sources, &asset.asset.source_id),
    }
}

fn ambiguous_skill_error(
    reference: &str,
    matches: &[&CatalogAsset],
    sources: &[Source],
    stage: &str,
) -> CliError {
    let mut sorted = matches.to_vec();
    sorted.sort_by(|left, right| left.asset.id.cmp(&right.asset.id));
    let candidates = sorted
        .iter()
        .map(|asset| {
            json!({
                "asset_id": asset.asset.id,
                "name": asset.asset.name,
                "source_id": asset.asset.source_id,
                "source_name": source_name_for(sources, &asset.asset.source_id),
            })
        })
        .collect::<Vec<_>>();
    let listing = sorted
        .iter()
        .map(|asset| {
            format!(
                "{} (source: {})",
                asset.asset.id,
                source_name_for(sources, &asset.asset.source_id)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    CliError::new(
        "AMBIGUOUS_SKILL_REF",
        format!(
            "ambiguous skill reference '{reference}' ({stage}): {} candidates: {listing}",
            sorted.len()
        ),
    )
    .with_hint("use the full asset_id or source:name to disambiguate")
    .with_details(json!({ "ref": reference, "candidates": candidates }))
}

#[cfg(test)]
#[path = "resolve_tests.rs"]
mod tests;
