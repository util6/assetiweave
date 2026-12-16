use std::collections::{BTreeMap, BTreeSet};

use super::targeting::target_link_name;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::catalog::{Asset, Source};
use crate::backend::domain::mounting::{AssetNameConflict, AssetNameConflictMember};
use serde_json::json;

/// Stable [`AppError::Domain`] code carried by mount-preflight name conflicts.
pub const ASSET_NAME_CONFLICT_CODE: &str = "asset_name_conflict";

/// Detect candidate assets that would deploy to the same final link name.
///
/// Grouping reuses the exact link-name rule applied when creating mount
/// symlinks ([`target_link_name`]). Only two or more distinct `asset_id`s in
/// one bucket count as a conflict; repeated references to the same asset are
/// ignored. Results are ordered by link name and member `asset_id` so callers
/// get deterministic structured output (usable by CLI views for
/// `name_conflicts` and by mount preflight errors).
pub fn detect_asset_name_conflicts(assets: &[Asset], sources: &[Source]) -> Vec<AssetNameConflict> {
    let source_names = sources
        .iter()
        .map(|source| (source.id.as_str(), source.name.as_str()))
        .collect::<BTreeMap<_, _>>();
    let mut buckets = BTreeMap::<String, BTreeMap<String, AssetNameConflictMember>>::new();
    for asset in assets {
        let link_name = target_link_name(asset);
        let member = AssetNameConflictMember {
            asset_id: asset.id.clone(),
            name: asset.name.clone(),
            source_id: asset.source_id.clone(),
            source_name: source_names
                .get(asset.source_id.as_str())
                .map(|name| (*name).to_string())
                .unwrap_or_default(),
        };
        buckets
            .entry(link_name)
            .or_default()
            .insert(asset.id.clone(), member);
    }
    buckets
        .into_iter()
        .filter(|(_, members)| members.len() > 1)
        .map(|(link_name, members)| AssetNameConflict {
            link_name,
            members: members.into_values().collect(),
        })
        .collect()
}

/// Fail-fast preflight for a candidate mount set.
///
/// Returns a structured `asset_name_conflict` error when any final link name
/// is claimed by two or more distinct assets. Callers must run this before
/// touching symlinks or `asset_mounts` so a conflict rejects the whole batch
/// atomically.
pub fn ensure_no_asset_name_conflicts(assets: &[Asset], sources: &[Source]) -> AppResult<()> {
    let conflicts = detect_asset_name_conflicts(assets, sources);
    if conflicts.is_empty() {
        return Ok(());
    }
    Err(asset_name_conflict_error(&conflicts))
}

pub fn asset_name_conflict_error(conflicts: &[AssetNameConflict]) -> AppError {
    let summary = conflicts
        .iter()
        .map(|conflict| {
            let asset_ids = conflict
                .members
                .iter()
                .map(|member| member.asset_id.as_str())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
                .join(", ");
            format!("{} ({})", conflict.link_name, asset_ids)
        })
        .collect::<Vec<_>>()
        .join("; ");
    AppError::Domain {
        code: ASSET_NAME_CONFLICT_CODE.to_string(),
        message: format!(
            "asset name conflict: multiple assets deploy to the same link name: {summary}"
        ),
        retryable: false,
        details: Some(Box::new(json!({ "conflicts": conflicts }))),
    }
}

#[cfg(test)]
#[path = "name_conflicts_tests.rs"]
mod tests;
