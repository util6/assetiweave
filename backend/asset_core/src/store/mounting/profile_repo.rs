use crate::backend::domain::{
    AssetKind, DeploymentStrategy, ProfileSafety, RuleSet, TargetProfile, TargetScope,
};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::SqlitePool;

use super::{
    codec::{decode_json_app, encode_json_app},
    sql,
};

#[derive(sqlx::FromRow)]
struct TargetProfileRow {
    id: String,
    name: String,
    provider_id: String,
    scope: String,
    workspace_root: Option<String>,
    strategy: String,
    target_dir: String,
    manifest_path: Option<String>,
    projection_path: Option<String>,
    enabled: i64,
    allow_remove: i64,
    allow_overwrite: i64,
    last_reconciled_at: Option<String>,
    last_reconcile_status: Option<String>,
    config_json: String,
}

fn encode_target_strategy(strategy: DeploymentStrategy) -> &'static str {
    match strategy {
        DeploymentStrategy::ManifestReference | DeploymentStrategy::ConfigMerge => {
            "manifest_reference"
        }
        DeploymentStrategy::CopyToTarget => "copy_to_target",
        DeploymentStrategy::SymlinkToSource
        | DeploymentStrategy::Render
        | DeploymentStrategy::Append => "symlink_to_source",
    }
}

fn decode_target_strategy(value: &str) -> StoreResult<DeploymentStrategy> {
    match value {
        "manifest_reference" => Ok(DeploymentStrategy::ManifestReference),
        "config_merge" => Ok(DeploymentStrategy::ConfigMerge),
        "symlink_to_source" | "symlink" => Ok(DeploymentStrategy::SymlinkToSource),
        "copy_to_target" | "copy" => Ok(DeploymentStrategy::CopyToTarget),
        "render" => Ok(DeploymentStrategy::Render),
        "append" => Ok(DeploymentStrategy::Append),
        other => Err(StoreError::Validation(format!(
            "unsupported skill_mount_targets.strategy: {other}"
        ))),
    }
}

impl TryFrom<TargetProfileRow> for TargetProfile {
    type Error = StoreError;

    fn try_from(row: TargetProfileRow) -> Result<Self, Self::Error> {
        let row_strategy = decode_target_strategy(&row.strategy)?;
        let config_value: serde_json::Value = decode_json_app(row.config_json.clone())?;
        let has_full_profile = config_value
            .as_object()
            .is_some_and(|map| map.contains_key("id") && map.contains_key("supported_kinds"));

        let mut profile = if has_full_profile {
            serde_json::from_value::<TargetProfile>(config_value)
                .map_err(|error| StoreError::External(error.to_string()))?
        } else {
            let app_kind = serde_json::from_value(serde_json::Value::String(
                row.provider_id.clone(),
            ))
            .ok();
            TargetProfile {
                id: row.id.clone(),
                name: row.name.clone(),
                app_kind,
                target_provider_id: row.provider_id.clone(),
                scope: TargetScope::from_db_str(&row.scope),
                workspace_root: row.workspace_root.clone(),
                target_paths: if row.target_dir.is_empty() {
                    Vec::new()
                } else {
                    vec![row.target_dir.clone()]
                },
                display_target_paths: Vec::new(),
                supported_kinds: vec![AssetKind::Skill],
                deployment_strategy: row_strategy,
                manifest_path: row.manifest_path.clone(),
                projection_path: row.projection_path.clone(),
                last_reconciled_at: row.last_reconciled_at.clone(),
                last_reconcile_status: row.last_reconcile_status.clone(),
                enabled: row.enabled == 1,
                include: RuleSet {
                    kinds: vec![AssetKind::Skill],
                    tags: vec![],
                    groups: vec![],
                    sources: vec![],
                    path_patterns: vec![],
                },
                exclude: RuleSet {
                    kinds: vec![],
                    tags: vec![],
                    groups: vec![],
                    sources: vec![],
                    path_patterns: vec![],
                },
                safety: ProfileSafety {
                    allow_remove: row.allow_remove == 1,
                    allow_overwrite: row.allow_overwrite == 1,
                },
            }
        };

        let effective_strategy = match (
            has_full_profile.then_some(profile.deployment_strategy),
            row_strategy,
        ) {
            (Some(DeploymentStrategy::ConfigMerge), DeploymentStrategy::ManifestReference) => {
                DeploymentStrategy::ConfigMerge
            }
            (Some(DeploymentStrategy::Render), DeploymentStrategy::SymlinkToSource) => {
                DeploymentStrategy::Render
            }
            (Some(DeploymentStrategy::Append), DeploymentStrategy::SymlinkToSource) => {
                DeploymentStrategy::Append
            }
            _ => row_strategy,
        };

        profile.id = row.id;
        profile.name = row.name;
        profile.target_provider_id = row.provider_id;
        profile.scope = TargetScope::from_db_str(&row.scope);
        profile.workspace_root = row.workspace_root;
        profile.deployment_strategy = effective_strategy;
        profile.manifest_path = row.manifest_path.or(profile.manifest_path);
        profile.projection_path = row.projection_path.or(profile.projection_path);
        profile.last_reconciled_at = row.last_reconciled_at;
        profile.last_reconcile_status = row.last_reconcile_status;
        profile.enabled = row.enabled == 1;
        profile.safety.allow_remove = row.allow_remove == 1;
        profile.safety.allow_overwrite = row.allow_overwrite == 1;
        if profile.target_paths.is_empty() && !row.target_dir.is_empty() {
            profile.target_paths = vec![row.target_dir];
        } else if !row.target_dir.is_empty() && !profile.target_paths.is_empty() {
            profile.target_paths[0] = row.target_dir;
        }
        profile.display_target_paths.clear();
        Ok(normalize_legacy_profile_provider_id(profile))
    }
}

pub async fn load_profiles_sqlx(pool: &SqlitePool) -> StoreResult<Vec<TargetProfile>> {
    let rows = sqlx::query_as::<_, TargetProfileRow>(sql::LIST_PROFILES)
        .fetch_all(pool)
        .await?;
    rows.into_iter().map(TargetProfile::try_from).collect()
}

pub async fn load_profile_sqlx(
    pool: &SqlitePool,
    profile_id: &str,
) -> StoreResult<Option<TargetProfile>> {
    sqlx::query_as::<_, TargetProfileRow>(sql::LOAD_PROFILE)
        .bind(profile_id)
        .fetch_optional(pool)
        .await?
        .map(TargetProfile::try_from)
        .transpose()
}

fn comparable_target_definition(mut profile: TargetProfile) -> TargetProfile {
    profile.display_target_paths.clear();
    profile.last_reconciled_at = None;
    profile.last_reconcile_status = None;
    profile
}

pub async fn upsert_profile_sqlx(pool: &SqlitePool, profile: &TargetProfile) -> StoreResult<()> {
    let mut profile = normalize_legacy_profile_provider_id(profile.clone());
    // #389 / ADR-0020: `display_target_paths` is a read-only projection resolved
    // at read boundaries, and `last_reconciled_*` are operational columns managed
    // solely by reconcile updates.
    profile.display_target_paths.clear();
    profile.last_reconciled_at = None;
    profile.last_reconcile_status = None;

    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let existing = sqlx::query_as::<_, TargetProfileRow>(sql::LOAD_PROFILE)
        .bind(&profile.id)
        .fetch_optional(&mut *tx)
        .await?
        .map(TargetProfile::try_from)
        .transpose()?
        .map(comparable_target_definition);
    if existing.as_ref() == Some(&profile) {
        return Ok(());
    }

    let now = Utc::now().to_rfc3339();
    let strategy = encode_target_strategy(profile.deployment_strategy);
    let target_dir = profile.target_paths.first().cloned().unwrap_or_default();
    let config_json = encode_json_app(&profile)?;
    sqlx::query(sql::UPSERT_PROFILE)
        .bind(&profile.id)
        .bind(&profile.name)
        .bind(&profile.target_provider_id)
        .bind(profile.scope.as_str())
        .bind(&profile.workspace_root)
        .bind(strategy)
        .bind(&target_dir)
        .bind(&profile.manifest_path)
        .bind(&profile.projection_path)
        .bind(if profile.enabled { 1_i64 } else { 0_i64 })
        .bind(if profile.safety.allow_remove {
            1_i64
        } else {
            0_i64
        })
        .bind(if profile.safety.allow_overwrite {
            1_i64
        } else {
            0_i64
        })
        .bind(&config_json)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::Skills,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn update_target_reconcile_status_sqlx(
    pool: &SqlitePool,
    target_id: &str,
    status: &str,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let updated = sqlx::query(sql::UPDATE_TARGET_RECONCILE_STATUS)
        .bind(target_id)
        .bind(&now)
        .bind(status)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if updated > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            &mut tx,
            crate::backend::domain::StateDomain::Skills,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

fn normalize_legacy_profile_provider_id(mut profile: TargetProfile) -> TargetProfile {
    if profile.target_provider_id.trim().is_empty() {
        profile.target_provider_id = profile
            .app_kind
            .map(|kind| format!("{kind:?}").to_lowercase())
            .unwrap_or_else(|| profile.id.clone());
    }
    profile
}

pub async fn delete_profile_sqlx(pool: &SqlitePool, profile_id: &str) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let deleted = sqlx::query(sql::DELETE_PROFILE)
        .bind(profile_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    // #389 (ADR-0025 / ADR-0028): bump `skills` in the same transaction as the
    // delete so cross-process deletion is observed without a partial window —
    // and only when a target row actually disappeared.
    if deleted > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            &mut tx,
            crate::backend::domain::StateDomain::Skills,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "profile_repo_tests.rs"]
mod tests;
