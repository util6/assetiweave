use sqlx::SqlitePool;

use super::mount_ops::*;
use super::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::catalog::AssetKind;
use crate::backend::domain::mounting::{
    AppKind, DeploymentStrategy, PhysicalMountStateDto, ProfileSafety, RuleSet, TargetProfile,
    TargetScope,
};

pub fn target_profile_from_input(input: TargetProfileInput) -> AppResult<TargetProfile> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::Validation("profile name is required".to_string()));
    }

    let id = input
        .id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| slug_profile_id(&name));
    if id.is_empty() {
        return Err(AppError::Validation("profile id is required".to_string()));
    }

    let scope = input.scope.unwrap_or(TargetScope::Global);
    let deployment_strategy = input
        .deployment_strategy
        .unwrap_or(DeploymentStrategy::SymlinkToSource);

    let workspace_root = match scope {
        TargetScope::Global => None,
        TargetScope::Workspace => {
            let raw = input
                .workspace_root
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .ok_or_else(|| {
                    AppError::Validation(
                        "workspace_root is required for workspace-scoped targets".to_string(),
                    )
                })?;
            Some(crate::backend::infrastructure::path_utils::normalize_path_for_storage(raw)?)
        }
    };

    let mut target_paths = input
        .target_paths
        .unwrap_or_default()
        .into_iter()
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
        .map(|path| crate::backend::infrastructure::path_utils::normalize_path_for_storage(&path))
        .collect::<Result<Vec<_>, _>>()?;
    if target_paths.is_empty() {
        if let Some(ws_root) = workspace_root.as_deref() {
            target_paths.push(join_portable_subpath(ws_root, ".agents/skills"));
        } else {
            return Err(AppError::Validation(
                "profile target path is required".to_string(),
            ));
        }
    }

    let app_kind = input.app_kind.or_else(|| {
        input
            .target_provider_id
            .is_none()
            .then_some(AppKind::Custom)
    });
    let target_provider_id = input
        .target_provider_id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| app_kind.map(|kind| format!("{kind:?}").to_lowercase()))
        .unwrap_or_else(|| id.clone());

    let mut manifest_path = input
        .manifest_path
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .map(|p| crate::backend::infrastructure::path_utils::normalize_path_for_storage(&p))
        .transpose()?;
    let mut projection_path = input
        .projection_path
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .map(|p| crate::backend::infrastructure::path_utils::normalize_path_for_storage(&p))
        .transpose()?;

    if scope == TargetScope::Workspace
        && deployment_strategy == DeploymentStrategy::ManifestReference
    {
        if manifest_path.is_none() {
            if let Some(ws_root) = workspace_root.as_deref() {
                manifest_path = Some(join_portable_subpath(ws_root, ".agents/skills.json"));
            }
        }
        if projection_path.is_none() {
            projection_path = Some(format!("~/.assetiweave/projections/workspace-{id}.skills.json"));
        }
    }

    let profile = TargetProfile {
        id,
        name,
        app_kind,
        target_provider_id,
        scope,
        workspace_root,
        target_paths,
        display_target_paths: Vec::new(),
        supported_kinds: input
            .supported_kinds
            .unwrap_or_else(|| vec![AssetKind::Skill]),
        deployment_strategy,
        manifest_path,
        projection_path,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: input.enabled.unwrap_or(true),
        include: input.include.unwrap_or_else(default_profile_include),
        exclude: input.exclude.unwrap_or_else(default_profile_exclude),
        safety: input.safety.unwrap_or(ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        }),
    };
    validate_target_profile(&profile)?;
    Ok(profile)
}

pub fn normalize_target_profile_paths(mut profile: TargetProfile) -> AppResult<TargetProfile> {
    profile.target_paths = profile
        .target_paths
        .iter()
        .map(|path| crate::backend::infrastructure::path_utils::normalize_path_for_storage(path))
        .collect::<Result<Vec<_>, _>>()?;
    profile.workspace_root = profile
        .workspace_root
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(crate::backend::infrastructure::path_utils::normalize_path_for_storage)
        .transpose()?;
    profile.manifest_path = profile
        .manifest_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(crate::backend::infrastructure::path_utils::normalize_path_for_storage)
        .transpose()?;
    profile.projection_path = profile
        .projection_path
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(crate::backend::infrastructure::path_utils::normalize_path_for_storage)
        .transpose()?;
    Ok(profile)
}

/// Derive the read-only, host-readable projection from the stored portable
/// anchors. Only read/output boundaries call this; the persistence path never
/// sees it (ADR-0020).
pub fn attach_display_target_paths(mut profile: TargetProfile) -> TargetProfile {
    profile.display_target_paths = profile
        .target_paths
        .iter()
        .map(|path| crate::backend::infrastructure::path_utils::display_path_or_original(path))
        .collect();
    profile
}

pub async fn load_target_profiles_sqlx(pool: &SqlitePool) -> AppResult<Vec<TargetProfile>> {
    crate::backend::store::load_profiles_sqlx(pool)
        .await?
        .into_iter()
        .map(|profile| normalize_target_profile_paths(profile).map(attach_display_target_paths))
        .collect()
}

pub async fn load_target_profile_sqlx(
    pool: &SqlitePool,
    profile_id: &str,
) -> AppResult<Option<TargetProfile>> {
    crate::backend::store::load_profile_sqlx(pool, profile_id)
        .await?
        .map(|profile| normalize_target_profile_paths(profile).map(attach_display_target_paths))
        .transpose()
}

pub async fn upsert_target_profile_sqlx(
    pool: &SqlitePool,
    profile: &TargetProfile,
) -> AppResult<()> {
    let profile = normalize_target_profile_paths(profile.clone())?;
    Ok(crate::backend::store::upsert_profile_sqlx(pool, &profile).await?)
}

pub async fn ensure_profile_can_be_deleted_sqlx(
    pool: &SqlitePool,
    profile_id: &str,
) -> AppResult<()> {
    if crate::backend::application::system::default_data::is_default_app_profile_id(profile_id) {
        return Err(AppError::Conflict(format!(
            "default app cannot be deleted: {profile_id}"
        )));
    }

    if scan_asset_mount_statuses_sqlx(pool, None)
        .await?
        .iter()
        .any(|status| {
            status.profile_id == profile_id && status.state == PhysicalMountStateDto::Mounted
        })
    {
        return Err(AppError::Conflict(format!(
            "profile has mounted assets: {profile_id}"
        )));
    }

    Ok(())
}

pub fn ensure_default_profile_update_is_allowed(
    existing: &TargetProfile,
    next: &TargetProfile,
) -> AppResult<()> {
    if crate::backend::application::system::default_data::is_default_app_profile_id(&existing.id)
        && existing.id != next.id
    {
        return Err(AppError::Conflict(format!(
            "default app profile id cannot be changed: {}",
            existing.id
        )));
    }
    Ok(())
}

pub fn validate_target_profile(profile: &TargetProfile) -> AppResult<()> {
    if profile.id.trim().is_empty() {
        return Err(AppError::Validation("profile id is required".to_string()));
    }
    if profile.name.trim().is_empty() {
        return Err(AppError::Validation("profile name is required".to_string()));
    }
    if profile.scope == TargetScope::Workspace
        && profile
            .workspace_root
            .as_deref()
            .map(str::trim)
            .is_none_or(str::is_empty)
    {
        return Err(AppError::Validation(
            "workspace_root is required for workspace-scoped targets".to_string(),
        ));
    }
    if profile
        .target_paths
        .iter()
        .map(|path| path.trim())
        .all(str::is_empty)
    {
        return Err(AppError::Validation(
            "profile target path is required".to_string(),
        ));
    }
    Ok(())
}

fn join_portable_subpath(root: &str, subpath: &str) -> String {
    let base = root.trim_end_matches(['/', '\\']);
    let sub = subpath.trim_start_matches(['/', '\\']);
    if base.is_empty() {
        sub.to_string()
    } else {
        format!("{base}/{sub}")
    }
}

fn default_profile_include() -> RuleSet {
    RuleSet {
        kinds: vec![AssetKind::Skill],
        tags: vec![],
        groups: vec![],
        sources: vec![],
        path_patterns: vec![],
    }
}

fn default_profile_exclude() -> RuleSet {
    RuleSet {
        kinds: vec![AssetKind::Unclassified],
        tags: vec![],
        groups: vec![],
        sources: vec![],
        path_patterns: vec![],
    }
}

fn slug_profile_id(name: &str) -> String {
    let mut id = String::new();
    let mut last_was_separator = false;
    for character in name.trim().chars().flat_map(char::to_lowercase) {
        if character.is_ascii_alphanumeric() {
            id.push(character);
            last_was_separator = false;
        } else if !last_was_separator && !id.is_empty() {
            id.push('-');
            last_was_separator = true;
        }
    }
    id.trim_matches('-').to_string()
}

#[cfg(test)]
#[path = "profile_ops_tests.rs"]
mod tests;
