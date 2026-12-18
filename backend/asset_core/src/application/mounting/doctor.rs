use super::drivers::driver_for_target;
use super::profile_ops::load_target_profiles_sqlx;
use super::targeting::resolve_link_target;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult;
use crate::backend::domain::{
    DeploymentStrategy, GitSyncStatus, PhysicalMountState, SkillDoctorIssue, SkillDoctorReport,
    SourceOrigin, TargetProfile,
};
use crate::backend::infrastructure::host_filesystem::HostFilesystem;
use crate::backend::infrastructure::path_utils::expand_path;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

impl AppService {
    /// Strictly read-only health diagnosis across Skill sources, indexed skills,
    /// target manifests, and physical mounts (never mutates SQLite or disk).
    pub async fn diagnose_skill_health(&self) -> AppResult<SkillDoctorReport> {
        let pool = self.db.pool();
        let sources = crate::backend::store::load_sources_sqlx(pool).await?;
        let assets = crate::backend::store::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        let targets = load_target_profiles_sqlx(pool).await?;
        let enabled_mounts =
            crate::backend::store::load_enabled_asset_mounts_sqlx(pool, None).await?;
        let catalog = self.runtime.target_catalog();

        let source_by_id: HashMap<&str, &Source> = sources
            .iter()
            .map(|source| (source.id.as_str(), source))
            .collect();
        let asset_by_id: HashMap<&str, &Asset> = assets
            .iter()
            .map(|asset| (asset.id.as_str(), asset))
            .collect();
        let target_by_id: HashMap<&str, &TargetProfile> = targets
            .iter()
            .map(|target| (target.id.as_str(), target))
            .collect();

        let mut issues = Vec::new();
        let mut reported_residual_paths: HashSet<String> = HashSet::new();
        let mut reported_missing_inherits_targets: HashSet<String> = HashSet::new();

        // 1. Source health checks: missing_local Git repos & polluted library root
        for source in &sources {
            if source.source_origin == SourceOrigin::GitRepo {
                let path_missing =
                    expand_path(&source.root_path).map(|p| !p.exists()).unwrap_or(false);
                if source.git_sync_status == Some(GitSyncStatus::MissingLocal) || path_missing {
                    issues.push(SkillDoctorIssue {
                        category: "missing_local_git_source".to_string(),
                        severity: "error".to_string(),
                        target_id: None,
                        source_id: Some(source.id.clone()),
                        skill_id: None,
                        path: Some(source.root_path.clone()),
                        message: format!(
                            "Git source '{}' local checkout is missing ({})",
                            source.name, source.root_path
                        ),
                        remediation:
                            "Run 'aiwc skill rehydrate' to clone the missing repository checkout."
                                .to_string(),
                    });
                }
            }

            if source.id == crate::backend::application::catalog::catalog_ops::SKILL_BACKUP_SOURCE_ID
                && crate::backend::application::catalog::catalog_ops::is_os_temp_dir_path(
                    &source.root_path,
                )
            {
                issues.push(SkillDoctorIssue {
                    category: "polluted_library_path".to_string(),
                    severity: "error".to_string(),
                    target_id: None,
                    source_id: Some(source.id.clone()),
                    skill_id: None,
                    path: Some(source.root_path.clone()),
                    message: format!(
                        "Skill library root '{}' points into an OS temporary directory",
                        source.root_path
                    ),
                    remediation: "Reset the Skill Library root path outside OS temporary directories."
                        .to_string(),
                });
            }
        }

        // 2. Unmanaged app_import loose skills check
        for asset in &assets {
            let Some(source) = source_by_id.get(asset.source_id.as_str()) else {
                continue;
            };
            if matches!(
                source.source_origin,
                SourceOrigin::AppTarget | SourceOrigin::AppLocal
            ) {
                issues.push(SkillDoctorIssue {
                    category: "unmanaged_app_import".to_string(),
                    severity: "warning".to_string(),
                    target_id: None,
                    source_id: Some(source.id.clone()),
                    skill_id: Some(asset.id.clone()),
                    path: Some(asset.stored_path.clone()),
                    message: format!(
                        "Skill '{}' is an unmanaged app-import copy from '{}' and cannot be directly mounted",
                        asset.name, source.name
                    ),
                    remediation: "Run 'aiwc skill backup <skill>' or move it into a Git repository source."
                        .to_string(),
                });
            }
        }

        // 3. Enabled mount inspection against target drivers
        let mut enabled_target_ids: HashSet<String> = HashSet::new();
        for mount in &enabled_mounts {
            let Some(target) = target_by_id.get(mount.profile_id.as_str()) else {
                continue;
            };
            let Some(asset) = asset_by_id.get(mount.asset_id.as_str()) else {
                continue;
            };
            enabled_target_ids.insert(target.id.clone());
            let legacy_paths = catalog
                .descriptor(&target.target_provider_id)
                .map(|descriptor| descriptor.legacy_paths.as_slice())
                .unwrap_or(&[]);
            let inspection = driver_for_target(target).inspect_skill(target, asset, legacy_paths)?;

            match inspection.drift_reason.as_deref() {
                Some("missing_inherits") => {
                    reported_missing_inherits_targets.insert(target.id.clone());
                    issues.push(SkillDoctorIssue {
                        category: "missing_inherits".to_string(),
                        severity: "error".to_string(),
                        target_id: Some(target.id.clone()),
                        source_id: Some(asset.source_id.clone()),
                        skill_id: Some(asset.id.clone()),
                        path: Some(inspection.target_path),
                        message: format!(
                            "Target '{}' entry manifest is missing inherits reference to AssetIWeave projection for skill '{}'",
                            target.name, asset.name
                        ),
                        remediation: format!(
                            "Run 'aiwc skill reconcile --target {}' to restore manifest inherits.",
                            target.id
                        ),
                    });
                    continue;
                }
                Some("legacy_symlink_residual") => {
                    let residual_key = format!("{}:{}", target.id, asset.id);
                    reported_residual_paths.insert(residual_key);
                    issues.push(SkillDoctorIssue {
                        category: "legacy_symlink_residual".to_string(),
                        severity: "warning".to_string(),
                        target_id: Some(target.id.clone()),
                        source_id: Some(asset.source_id.clone()),
                        skill_id: Some(asset.id.clone()),
                        path: Some(inspection.target_path),
                        message: format!(
                            "Manifest target '{}' still has a legacy symlink for skill '{}'",
                            target.name, asset.name
                        ),
                        remediation:
                            "Run target migration or reconcile to remove residual legacy symlinks."
                                .to_string(),
                    });
                    continue;
                }
                _ => {}
            }

            match inspection.state {
                PhysicalMountState::Broken => issues.push(SkillDoctorIssue {
                    category: "broken_mount".to_string(),
                    severity: "error".to_string(),
                    target_id: Some(target.id.clone()),
                    source_id: Some(asset.source_id.clone()),
                    skill_id: Some(asset.id.clone()),
                    path: Some(inspection.target_path),
                    message: format!(
                        "Skill '{}' mount on target '{}' is broken{}",
                        asset.name,
                        target.name,
                        inspection
                            .drift_reason
                            .as_deref()
                            .map(|reason| format!(" ({reason})"))
                            .unwrap_or_default()
                    ),
                    remediation: format!(
                        "Run 'aiwc skill reconcile --target {}' to repair or restore the mount.",
                        target.id
                    ),
                }),
                PhysicalMountState::Conflict => issues.push(SkillDoctorIssue {
                    category: "mount_conflict".to_string(),
                    severity: "error".to_string(),
                    target_id: Some(target.id.clone()),
                    source_id: Some(asset.source_id.clone()),
                    skill_id: Some(asset.id.clone()),
                    path: Some(inspection.target_path),
                    message: format!(
                        "Target '{}' has an unmanaged file or external symlink conflicting with skill '{}'",
                        target.name, asset.name
                    ),
                    remediation:
                        "Inspect and move/remove the conflicting unmanaged entry before reconciling."
                            .to_string(),
                }),
                PhysicalMountState::Mounted => {}
                PhysicalMountState::NotMounted => {
                    if !matches!(target.deployment_strategy, DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge) {
                        issues.push(SkillDoctorIssue {
                            category: "broken_mount".to_string(),
                            severity: "error".to_string(),
                            target_id: Some(target.id.clone()),
                            source_id: Some(asset.source_id.clone()),
                            skill_id: Some(asset.id.clone()),
                            path: Some(inspection.target_path),
                            message: format!(
                                "Enabled mount intent for skill '{}' on target '{}' is missing on disk",
                                asset.name, target.name
                            ),
                            remediation: format!(
                                "Run 'aiwc skill reconcile --target {}' to restore missing symlinks.",
                                target.id
                            ),
                        });
                    }
                }
            }
        }

        // 4. Residual legacy symlink scan on ManifestReference targets (even without enabled mount rows)
        let managed_roots: Vec<PathBuf> = sources
            .iter()
            .filter_map(|source| expand_path(&source.root_path).ok())
            .collect();
        let filesystem = HostFilesystem::current();
        for target in &targets {
            if !target.enabled
                || !matches!(
                    target.deployment_strategy,
                    DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge
                )
            {
                continue;
            }
            if enabled_target_ids.contains(&target.id)
                && !reported_missing_inherits_targets.contains(&target.id)
            {
                if let Ok((manifest_path, projection_path)) =
                    super::drivers::manifest_driver::resolve_manifest_paths(target)
                {
                    let has_inherits =
                        super::drivers::manifest_driver::read_json_object_or_empty(&manifest_path)
                            .ok()
                            .and_then(|(obj, raw)| {
                                raw.map(|_| {
                                    super::drivers::manifest_driver::inherits_includes_projection(
                                        &obj,
                                        &projection_path,
                                    )
                                })
                            })
                            .unwrap_or(false);
                    if !has_inherits {
                        reported_missing_inherits_targets.insert(target.id.clone());
                        issues.push(SkillDoctorIssue {
                            category: "missing_inherits".to_string(),
                            severity: "error".to_string(),
                            target_id: Some(target.id.clone()),
                            source_id: None,
                            skill_id: None,
                            path: Some(manifest_path.to_string_lossy().to_string()),
                            message: format!(
                                "Target '{}' entry manifest is missing inherits reference to AssetIWeave projection ({})",
                                target.name,
                                projection_path.display()
                            ),
                            remediation: format!(
                                "Run 'aiwc skill reconcile --target {}' to restore manifest inherits.",
                                target.id
                            ),
                        });
                    }
                }
            }
            let legacy_paths = catalog
                .descriptor(&target.target_provider_id)
                .map(|descriptor| descriptor.legacy_paths.as_slice())
                .unwrap_or(&[]);
            for dir_raw in target.target_paths.iter().chain(legacy_paths.iter()) {
                let Ok(dir) = expand_path(dir_raw) else {
                    continue;
                };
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
                    let is_managed = managed_roots
                        .iter()
                        .any(|root| filesystem.is_within(&resolved, root));
                    if !is_managed {
                        continue;
                    }
                    let matched_skill_id = assets
                        .iter()
                        .find(|asset| {
                            crate::backend::infrastructure::path_utils::resolve_asset_path(asset)
                                .is_ok_and(|p| p == resolved)
                        })
                        .map(|asset| asset.id.clone());
                    if let Some(ref skill_id) = matched_skill_id {
                        if reported_residual_paths.contains(&format!("{}:{skill_id}", target.id)) {
                            continue;
                        }
                    }
                    issues.push(SkillDoctorIssue {
                        category: "legacy_symlink_residual".to_string(),
                        severity: "warning".to_string(),
                        target_id: Some(target.id.clone()),
                        source_id: None,
                        skill_id: matched_skill_id,
                        path: Some(entry_path.to_string_lossy().to_string()),
                        message: format!(
                            "Manifest target '{}' still contains residual managed symlink {}",
                            target.name,
                            entry_path.display()
                        ),
                        remediation:
                            "Run target migration or remove residual symlinks inside the manifest target."
                                .to_string(),
                    });
                }
            }
            let _ = &enabled_target_ids;
            let _ = &reported_missing_inherits_targets;
        }

        let error_count = issues
            .iter()
            .filter(|issue| issue.severity == "error")
            .count();
        let warning_count = issues.len().saturating_sub(error_count);

        Ok(SkillDoctorReport {
            healthy: issues.is_empty(),
            issue_count: issues.len(),
            error_count,
            warning_count,
            checked_targets: targets.len(),
            checked_sources: sources.len(),
            checked_skills: assets.len(),
            issues,
        })
    }
}

#[cfg(test)]
#[path = "doctor_tests.rs"]
mod tests;
