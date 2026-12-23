use crate::catalog::{stable_asset_id, Asset, AssetFormat, AssetKind, Source};
use asset_core::contracts::InfraResult;
use asset_core::host::path_utils::{
    expand_path, hash_path, normalize_relative_path, normalize_std_path_for_storage,
};
use std::fs;
use std::path::Path;

pub fn refresh_recorded_asset(
    source: &Source,
    asset: &Asset,
    timestamp: &str,
) -> InfraResult<Option<Asset>> {
    let Ok(asset_path) = expand_path(&asset.stored_path) else {
        return Ok(None);
    };
    let asset_path = asset_path.as_path();
    if !asset_path.exists() {
        return Ok(None);
    }

    let description_path = recorded_description_path(source, asset, asset_path);
    let raw_entry = fs::read_to_string(&description_path).ok();
    let parsed = raw_entry
        .as_deref()
        .map(crate::catalog::parse_skill_frontmatter)
        .unwrap_or_default();
    let skill_dir = if matches!(asset.format, AssetFormat::Directory) {
        Some(asset_path)
    } else {
        asset_path.parent()
    };
    let metadata = raw_entry
        .as_deref()
        .map(|text| crate::catalog::compute_skill_metadata(skill_dir, text))
        .unwrap_or_else(|| crate::catalog::compute_skill_metadata(skill_dir, ""));
    let slug = if matches!(asset.format, AssetFormat::Directory) {
        crate::catalog::normalize_skill_slug(&asset.name)
    } else {
        crate::catalog::normalize_skill_slug(parsed.name.as_deref().unwrap_or(&asset.name))
    };
    let content_path = if matches!(asset.format, AssetFormat::Directory) {
        asset_path
    } else {
        description_path.as_path()
    };
    let description = parsed.description;
    let content_hash = hash_path(content_path)?;
    let changed = asset.content_hash.as_deref() != Some(content_hash.as_str())
        || asset.description != description
        || asset.slug != slug
        || asset.invocation_mode != parsed.invocation_mode
        || asset.metadata != metadata;

    let mut refreshed = asset.clone();
    refreshed.slug = slug;
    refreshed.invocation_mode = parsed.invocation_mode;
    refreshed.metadata = metadata;
    refreshed.description = description;
    refreshed.content_hash = Some(content_hash);
    if changed {
        refreshed.updated_at = timestamp.to_string();
    }
    Ok(Some(refreshed))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_asset(
    source: &Source,
    root: &Path,
    asset_path: &Path,
    relative_path: &str,
    entry_file: Option<&Path>,
    kind: AssetKind,
    detector_id: &str,
    detector_version: u32,
    format: AssetFormat,
    timestamp: &str,
) -> InfraResult<Asset> {
    let name = if matches!(format, AssetFormat::Directory) {
        asset_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(relative_path)
            .to_string()
    } else {
        asset_path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or(relative_path)
            .to_string()
    };
    let description_path = entry_file.unwrap_or(asset_path);
    let raw_entry = fs::read_to_string(description_path).ok();
    let parsed = raw_entry
        .as_deref()
        .map(crate::catalog::parse_skill_frontmatter)
        .unwrap_or_default();
    let skill_dir = if matches!(format, AssetFormat::Directory) {
        Some(asset_path)
    } else {
        asset_path.parent()
    };
    let metadata = raw_entry
        .as_deref()
        .map(|text| crate::catalog::compute_skill_metadata(skill_dir, text))
        .unwrap_or_else(|| crate::catalog::compute_skill_metadata(skill_dir, ""));
    let slug = if matches!(format, AssetFormat::Directory) {
        crate::catalog::normalize_skill_slug(&name)
    } else {
        crate::catalog::normalize_skill_slug(parsed.name.as_deref().unwrap_or(&name))
    };
    let content_path = if matches!(format, AssetFormat::Directory) {
        asset_path
    } else {
        description_path
    };
    let description = parsed.description;
    let content_hash = hash_path(content_path).ok();
    let id = stable_asset_id(&source.id, relative_path);
    let entry_file_relative = entry_file
        .and_then(|entry| entry.strip_prefix(root).ok())
        .map(normalize_relative_path);

    Ok(Asset {
        id,
        source_id: source.id.clone(),
        slug,
        name,
        kind,
        detector_id: detector_id.to_string(),
        detector_version,
        format,
        relative_path: relative_path.to_string(),
        stored_path: normalize_std_path_for_storage(asset_path)?,
        entry_file: entry_file_relative,
        description,
        invocation_mode: parsed.invocation_mode,
        content_hash,
        metadata,
        discovered_at: timestamp.to_string(),
        updated_at: timestamp.to_string(),
    })
}

fn recorded_description_path(
    source: &Source,
    asset: &Asset,
    asset_path: &Path,
) -> std::path::PathBuf {
    if let Some(entry_file) = asset.entry_file.as_deref() {
        if let Ok(root) = expand_path(&source.root_path) {
            let entry_path = root.join(entry_file);
            if entry_path.exists() {
                return entry_path;
            }
        }
    }

    if matches!(asset.format, AssetFormat::Directory) {
        let skill_entry = asset_path.join("SKILL.md");
        if skill_entry.exists() {
            return skill_entry;
        }
    }

    asset_path.to_path_buf()
}
