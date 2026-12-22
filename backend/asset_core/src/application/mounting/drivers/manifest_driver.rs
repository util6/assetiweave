use super::MountDriver;
use crate::backend::application::mounting::name_conflicts::ensure_no_asset_name_conflicts;
use crate::backend::application::mounting::targeting::{resolve_link_target, same_path, MountInspection};
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::{
    Asset, PhysicalMountState, Source, TargetProfile, TargetReconcileResult, TargetScope,
};
use crate::backend::infrastructure::host_filesystem::HostFilesystem;
use crate::backend::infrastructure::path_utils::{app_home_dir, expand_path};
use crate::backend::infrastructure::scanner::skill_paths::resolve_asset_path;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub struct AntigravityManifestDriver;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct SkillsManifestEntry {
    path: String,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    include_only: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ProjectionManifestFile {
    entries: Vec<SkillsManifestEntry>,
}

pub(crate) fn resolve_manifest_paths(target: &TargetProfile) -> AppResult<(PathBuf, PathBuf)> {
    let manifest_raw = target
        .manifest_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            if target.target_provider_id == "antigravity" || target.id == "antigravity" {
                Some("~/.gemini/config/skills.json".to_string())
            } else if target.scope == TargetScope::Workspace {
                target
                    .workspace_root
                    .as_deref()
                    .map(str::trim)
                    .filter(|ws| !ws.is_empty())
                    .map(|ws| {
                        format!(
                            "{}/.agents/skills.json",
                            ws.trim_end_matches(['/', '\\'])
                        )
                    })
            } else {
                None
            }
        })
        .ok_or_else(|| {
            AppError::Validation(format!(
                "target {} does not configure manifest_path",
                target.id
            ))
        })?;
    let manifest_path = expand_path(&manifest_raw)?;

    let projection_path = if let Some(raw) = target
        .projection_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        expand_path(raw)?
    } else if let Ok(home) = app_home_dir() {
        let filename = if target.scope == TargetScope::Workspace {
            format!("workspace-{}.skills.json", target.id)
        } else {
            format!("{}.skills.json", target.id)
        };
        home.join("projections").join(filename)
    } else {
        manifest_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(format!(".assetiweave.{}.skills.json", target.id))
    };

    Ok((manifest_path, projection_path))
}

fn asset_entry_dir_and_name(asset: &Asset) -> AppResult<(PathBuf, String)> {
    let resolved = resolve_asset_path(asset)?;
    let parent = resolved
        .parent()
        .ok_or_else(|| {
            AppError::Validation(format!(
                "skill path is missing parent directory: {}",
                resolved.display()
            ))
        })?
        .to_path_buf();
    let dir_name = resolved
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_string)
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| asset.effective_slug().to_string());
    Ok((parent, dir_name))
}

fn build_projection_payload(enabled_assets: &[Asset]) -> AppResult<ProjectionManifestFile> {
    let mut grouped: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for asset in enabled_assets {
        let (parent_dir, entry_name) = asset_entry_dir_and_name(asset)?;
        grouped
            .entry(parent_dir.to_string_lossy().to_string())
            .or_default()
            .insert(entry_name);
    }

    let entries = grouped
        .into_iter()
        .filter(|(_, names)| !names.is_empty())
        .map(|(path, names)| SkillsManifestEntry {
            path,
            include_only: names.into_iter().collect(),
        })
        .collect();
    Ok(ProjectionManifestFile { entries })
}

fn projection_contains_skill(projection: &ProjectionManifestFile, parent_dir: &Path, entry_name: &str) -> bool {
    projection.entries.iter().any(|entry| {
        let entry_path = Path::new(&entry.path);
        (entry_path == parent_dir || same_path(entry_path, parent_dir))
            && (entry.include_only.is_empty()
                || entry.include_only.iter().any(|item| item == entry_name))
    })
}

pub(crate) fn read_json_object_or_empty(path: &Path) -> AppResult<(Map<String, Value>, Option<String>)> {
    match fs::read_to_string(path) {
        Ok(raw) => {
            let value: Value = serde_json::from_str(&raw).map_err(|error| {
                AppError::Conflict(format!(
                    "manifest file is not valid JSON ({}): {error}",
                    path.display()
                ))
            })?;
            let obj = value.as_object().cloned().ok_or_else(|| {
                AppError::Conflict(format!(
                    "manifest root must be a JSON object: {}",
                    path.display()
                ))
            })?;
            Ok((obj, Some(raw)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((Map::new(), None)),
        Err(error) => Err(AppError::External(error.to_string())),
    }
}

pub(crate) fn inherits_includes_projection(manifest_obj: &Map<String, Value>, projection_path: &Path) -> bool {
    let Some(inherits) = manifest_obj.get("inherits").and_then(Value::as_array) else {
        return false;
    };
    inherits.iter().any(|item| {
        item.as_str().is_some_and(|raw| {
            let candidate = expand_path(raw).unwrap_or_else(|_| PathBuf::from(raw));
            candidate == projection_path || same_path(&candidate, projection_path)
        })
    })
}

fn remove_inherits_registration(
    manifest_obj: &mut Map<String, Value>,
    projection_path: &Path,
) {
    let Some(Value::Array(list)) = manifest_obj.get_mut("inherits") else {
        return;
    };
    list.retain(|item| {
        !item.as_str().is_some_and(|raw| {
            let candidate = expand_path(raw).unwrap_or_else(|_| PathBuf::from(raw));
            candidate == projection_path || same_path(&candidate, projection_path)
        })
    });
    if list.is_empty() {
        manifest_obj.remove("inherits");
    }
}

fn manifest_is_otherwise_empty(manifest_obj: &Map<String, Value>) -> bool {
    manifest_obj.iter().all(|(key, value)| match key.as_str() {
        "entries" => value.as_array().is_some_and(|items| items.is_empty()),
        "inherits" => value.as_array().is_some_and(|items| items.is_empty()),
        _ => false,
    })
}

fn cleanup_empty_workspace_parent(target: &TargetProfile, child_dir: Option<&Path>) {
    let Some(dir) = child_dir else {
        return;
    };
    let Some(ws_raw) = target
        .workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return;
    };
    let Ok(ws_root) = expand_path(ws_raw) else {
        return;
    };
    let filesystem = HostFilesystem::current();
    if dir != ws_root && filesystem.is_within(dir, &ws_root) {
        let _ = fs::remove_dir(dir);
    }
}

fn ensure_inherits_registered(
    manifest_obj: &mut Map<String, Value>,
    projection_path: &Path,
) -> AppResult<()> {
    let projection_str = projection_path.to_string_lossy().to_string();
    match manifest_obj.get_mut("inherits") {
        None => {
            manifest_obj.insert(
                "inherits".to_string(),
                Value::Array(vec![Value::String(projection_str)]),
            );
            Ok(())
        }
        Some(Value::Array(list)) => {
            let already_present = list.iter().any(|item| {
                item.as_str().is_some_and(|raw| {
                    let candidate = expand_path(raw).unwrap_or_else(|_| PathBuf::from(raw));
                    candidate == projection_path || same_path(&candidate, projection_path)
                })
            });
            if !already_present {
                list.push(Value::String(projection_str));
            }
            Ok(())
        }
        Some(_) => Err(AppError::Conflict(
            "manifest 'inherits' field must be an array of strings".to_string(),
        )),
    }
}

fn atomic_write_text(path: &Path, contents: &str) -> AppResult<()> {
    crate::backend::infrastructure::runtime::config::ensure_test_filesystem_mutation_isolated(
        path,
        "write_manifest",
    )?;
    let parent = path.parent().ok_or_else(|| {
        AppError::External(format!("missing parent directory for {}", path.display()))
    })?;
    fs::create_dir_all(parent).map_err(AppError::external)?;

    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("manifest.json");
    let temp_path = parent.join(format!(".{file_name}.tmp-{}", Uuid::new_v4()));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();

    if let Err(error) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(AppError::External(error.to_string()));
    }
    Ok(())
}

fn has_legacy_symlink_for_skill(
    target: &TargetProfile,
    legacy_paths: &[String],
    source_path: &Path,
) -> bool {
    let mut dirs_to_check = Vec::new();
    for raw in &target.target_paths {
        if let Ok(path) = expand_path(raw) {
            dirs_to_check.push(path);
        }
    }
    for raw in legacy_paths {
        if let Ok(path) = expand_path(raw) {
            if !dirs_to_check.iter().any(|existing| existing == &path) {
                dirs_to_check.push(path);
            }
        }
    }

    for dir in dirs_to_check {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&entry_path) else {
                continue;
            };
            if !meta.file_type().is_symlink() {
                continue;
            }
            let Ok(linked) = fs::read_link(&entry_path) else {
                continue;
            };
            let resolved = resolve_link_target(&entry_path, &linked);
            if same_path(&resolved, source_path) {
                return true;
            }
        }
    }
    false
}

impl MountDriver for AntigravityManifestDriver {
    fn inspect_skill(
        &self,
        target: &TargetProfile,
        asset: &Asset,
        legacy_paths: &[String],
    ) -> AppResult<MountInspection> {
        let (manifest_path, projection_path) = resolve_manifest_paths(target)?;
        let (parent_dir, entry_name) = asset_entry_dir_and_name(asset)?;
        let source_path = resolve_asset_path(asset)?;
        let target_dir_label = projection_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_string_lossy()
            .to_string();
        let target_path_label = manifest_path.to_string_lossy().to_string();

        if !source_path.exists() {
            return Ok(MountInspection {
                target_dir: target_dir_label,
                target_path: target_path_label,
                state: PhysicalMountState::Broken,
                linked_source: None,
                drift_reason: Some("source_path_missing".to_string()),
            });
        }

        let legacy_residual = has_legacy_symlink_for_skill(target, legacy_paths, &source_path);

        let in_projection = match fs::read_to_string(&projection_path) {
            Ok(raw) => serde_json::from_str::<ProjectionManifestFile>(&raw)
                .map(|proj| projection_contains_skill(&proj, &parent_dir, &entry_name))
                .unwrap_or(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => false,
        };

        let has_inherits = match fs::read_to_string(&manifest_path) {
            Ok(raw) => serde_json::from_str::<Map<String, Value>>(&raw)
                .map(|obj| inherits_includes_projection(&obj, &projection_path))
                .unwrap_or(false),
            Err(_) => false,
        };

        let (state, drift_reason, linked_source) = match (in_projection, has_inherits, legacy_residual) {
            (true, true, true) => (
                PhysicalMountState::Mounted,
                Some("legacy_symlink_residual".to_string()),
                Some(source_path.to_string_lossy().to_string()),
            ),
            (true, true, false) => (
                PhysicalMountState::Mounted,
                None,
                Some(source_path.to_string_lossy().to_string()),
            ),
            (true, false, _) => (
                PhysicalMountState::Broken,
                Some("missing_inherits".to_string()),
                Some(source_path.to_string_lossy().to_string()),
            ),
            (false, _, true) => (
                PhysicalMountState::NotMounted,
                Some("legacy_symlink_residual".to_string()),
                None,
            ),
            (false, _, false) => (PhysicalMountState::NotMounted, None, None),
        };

        Ok(MountInspection {
            target_dir: target_dir_label,
            target_path: target_path_label,
            state,
            linked_source,
            drift_reason,
        })
    }

    fn reconcile_target(
        &self,
        target: &TargetProfile,
        enabled_assets: &[Asset],
        sources: &[Source],
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult> {
        ensure_no_asset_name_conflicts(enabled_assets, sources)?;
        let (manifest_path, projection_path) = resolve_manifest_paths(target)?;

        if target.scope == TargetScope::Workspace && enabled_assets.is_empty() {
            return cleanup_workspace_manifest_target(target, &manifest_path, &projection_path, dry_run);
        }

        let projection = build_projection_payload(enabled_assets)?;
        let mut projection_text = serde_json::to_string_pretty(&projection)
            .map_err(|error| AppError::External(error.to_string()))?;
        projection_text.push('\n');
        let existing_projection_text = fs::read_to_string(&projection_path).ok();
        let projection_changed = existing_projection_text.as_deref() != Some(projection_text.as_str());

        let (mut manifest_obj, existing_manifest_raw) = read_json_object_or_empty(&manifest_path)?;
        ensure_inherits_registered(&mut manifest_obj, &projection_path)?;
        let mut manifest_text = serde_json::to_string_pretty(&Value::Object(manifest_obj))
            .map_err(|error| AppError::External(error.to_string()))?;
        manifest_text.push('\n');
        let manifest_changed = existing_manifest_raw.as_deref() != Some(manifest_text.as_str());

        let changed = projection_changed || manifest_changed;
        if !dry_run {
            if projection_changed {
                atomic_write_text(&projection_path, &projection_text)?;
            }
            if manifest_changed {
                atomic_write_text(&manifest_path, &manifest_text)?;
            }
        }

        Ok(TargetReconcileResult {
            target_id: target.id.clone(),
            strategy: target.deployment_strategy,
            dry_run,
            manifest_path: Some(manifest_path.to_string_lossy().to_string()),
            projection_path: Some(projection_path.to_string_lossy().to_string()),
            applied_count: enabled_assets.len(),
            removed_count: 0,
            skipped_conflicts: Vec::new(),
            changed,
        })
    }

    fn cleanup_target(
        &self,
        target: &TargetProfile,
        dry_run: bool,
    ) -> AppResult<TargetReconcileResult> {
        let (manifest_path, projection_path) = resolve_manifest_paths(target)?;
        cleanup_workspace_manifest_target(target, &manifest_path, &projection_path, dry_run)
    }
}

#[cfg(test)]
#[path = "manifest_driver_tests.rs"]
mod tests;

fn cleanup_workspace_manifest_target(
    target: &TargetProfile,
    manifest_path: &Path,
    projection_path: &Path,
    dry_run: bool,
) -> AppResult<TargetReconcileResult> {
    let projection_exists = projection_path.exists();
    let (mut manifest_obj, existing_manifest_raw) = read_json_object_or_empty(manifest_path)?;
    let manifest_existed = existing_manifest_raw.is_some();
    remove_inherits_registration(&mut manifest_obj, projection_path);

    let remove_manifest_file = manifest_existed && manifest_is_otherwise_empty(&manifest_obj);
    let mut updated_manifest_text = None;
    let mut manifest_changed = false;
    if remove_manifest_file {
        manifest_changed = true;
    } else if manifest_existed {
        let mut text = serde_json::to_string_pretty(&Value::Object(manifest_obj))
            .map_err(|error| AppError::External(error.to_string()))?;
        text.push('\n');
        manifest_changed = existing_manifest_raw.as_deref() != Some(text.as_str());
        if manifest_changed {
            updated_manifest_text = Some(text);
        }
    }

    let changed = projection_exists || manifest_changed;
    if !dry_run {
        if projection_exists {
            crate::backend::infrastructure::runtime::config::ensure_test_filesystem_mutation_isolated(
                projection_path,
                "remove_projection",
            )?;
            let _ = fs::remove_file(projection_path);
        }
        if remove_manifest_file {
            crate::backend::infrastructure::runtime::config::ensure_test_filesystem_mutation_isolated(
                manifest_path,
                "remove_manifest",
            )?;
            let _ = fs::remove_file(manifest_path);
            cleanup_empty_workspace_parent(target, manifest_path.parent());
        } else if let Some(text) = updated_manifest_text {
            atomic_write_text(manifest_path, &text)?;
        }
    }

    Ok(TargetReconcileResult {
        target_id: target.id.clone(),
        strategy: target.deployment_strategy,
        dry_run,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        projection_path: Some(projection_path.to_string_lossy().to_string()),
        applied_count: 0,
        removed_count: 0,
        skipped_conflicts: Vec::new(),
        changed,
    })
}
