//! Multi-skill x multi-profile batch mount/unmount orchestration (#462 / #465).
//!
//! These additive `AppService` entry points keep the existing single-asset and
//! single-group APIs untouched while providing:
//! - all-profile preflight (profile lookup + shared same-name conflict check)
//!   before the first filesystem or SQLite mutation on any target profile;
//! - read-only `dry_run` previews that never create/remove symlinks or write
//!   mount intents;
//! - structured per-profile outcomes with deterministic counts and errors.

use crate::backend::application::prelude::*;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::mounting::{
    SkillBatchMountOutcome, SkillBatchProfileOutcome, SkillGroupUnionMountOutcome,
    SkillGroupUnionSummary, SkillMountOperationError,
};

impl AppService {
    /// Mount or unmount an explicit list of skill assets on one or more target
    /// profiles. Same-name conflicts across the whole candidate set reject the
    /// batch before any profile is mutated.
    pub async fn apply_skill_batch_mount(
        &self,
        asset_ids: Vec<String>,
        profile_ids: Vec<String>,
        enabled: bool,
        dry_run: bool,
    ) -> AppResult<SkillBatchMountOutcome> {
        let asset_ids = dedupe_ordered(asset_ids);
        let profile_ids = dedupe_ordered(profile_ids);
        if asset_ids.is_empty() {
            return Err(AppError::Validation(
                "at least one skill is required".to_string(),
            ));
        }
        if profile_ids.is_empty() {
            return Err(AppError::Validation(
                "at least one target profile is required".to_string(),
            ));
        }

        let pool = self.db.pool();
        let all_assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
        let asset_by_id = all_assets
            .into_iter()
            .map(|asset| (asset.id.clone(), asset))
            .collect::<HashMap<_, _>>();
        let mut candidates = Vec::with_capacity(asset_ids.len());
        for asset_id in &asset_ids {
            let asset = asset_by_id
                .get(asset_id.as_str())
                .ok_or_else(|| AppError::NotFound(format!("asset not found: {asset_id}")))?;
            if asset.kind != AssetKind::Skill {
                return Err(AppError::Validation(format!(
                    "only skill assets can be mounted in a batch: {asset_id}"
                )));
            }
            candidates.push(asset.clone());
        }
        let sources = crate::backend::store::load_sources_sqlx(pool).await?;
        let profiles = load_profiles_in_order(pool, &profile_ids).await?;

        // Fail-fast preflight: shared same-name check runs over the complete
        // candidate set before touching ANY target profile.
        if enabled {
            super::name_conflicts::ensure_no_asset_name_conflicts(&candidates, &sources)?;
        }

        let source_by_id = sources
            .into_iter()
            .map(|source| (source.id.clone(), source))
            .collect::<HashMap<_, _>>();
        let results = run_profiles_batch(
            pool,
            &profiles,
            &candidates,
            &source_by_id,
            enabled,
            dry_run,
        )
        .await?;
        let summary = summarize_profile_outcomes(&results);
        Ok(SkillBatchMountOutcome {
            dry_run,
            enabled,
            requested_count: summary.requested_count,
            updated_count: summary.updated_count,
            error_count: summary.error_count,
            errors: summary.errors,
            results,
        })
    }

    /// Clear all enabled managed mount intents on one or more target profiles.
    /// Destructive writes require `--yes`; `dry_run` stays a read-only preview.
    pub async fn unmount_all_managed_skill_mounts(
        &self,
        profile_ids: Vec<String>,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<SkillBatchMountOutcome> {
        if !dry_run && !yes {
            return Err(AppError::Validation(
                "skill unmount --all requires --yes".to_string(),
            ));
        }
        let profile_ids = dedupe_ordered(profile_ids);
        if profile_ids.is_empty() {
            return Err(AppError::Validation(
                "at least one target profile is required".to_string(),
            ));
        }

        let pool = self.db.pool();
        let profiles = load_profiles_in_order(pool, &profile_ids).await?;
        let all_assets = crate::backend::store::load_assets_sqlx(pool, None).await?;
        let asset_by_id = all_assets
            .into_iter()
            .map(|asset| (asset.id.clone(), asset))
            .collect::<HashMap<_, _>>();
        let empty_sources = HashMap::new();

        let mut results = Vec::with_capacity(profiles.len());
        for profile in &profiles {
            let enabled_mounts =
                crate::backend::store::load_enabled_asset_mounts_sqlx(pool, Some(&profile.id))
                    .await?;
            let mut assets = Vec::new();
            let mut orphan_errors = Vec::new();
            for mount in enabled_mounts {
                match asset_by_id.get(mount.asset_id.as_str()) {
                    Some(asset) if asset.kind == AssetKind::Skill => assets.push(asset.clone()),
                    Some(_) => {}
                    None => orphan_errors.push(SkillMountOperationError {
                        asset_id: mount.asset_id.clone(),
                        asset_name: None,
                        message: format!("asset not found: {}", mount.asset_id),
                    }),
                }
            }
            let mut outcome =
                build_profile_outcome(pool, profile, &assets, &empty_sources, false, dry_run)
                    .await?;
            outcome.requested_count += orphan_errors.len();
            outcome.error_count += orphan_errors.len();
            outcome.errors.extend(orphan_errors);
            results.push(outcome);
        }
        let summary = summarize_profile_outcomes(&results);
        Ok(SkillBatchMountOutcome {
            dry_run,
            enabled: false,
            requested_count: summary.requested_count,
            updated_count: summary.updated_count,
            error_count: summary.error_count,
            errors: summary.errors,
            results,
        })
    }

    /// Overlay-mount (or unmount) the deduplicated union of one or more skill
    /// groups onto one or more target profiles. Disabled groups are rejected
    /// consistently with the single-group workflow. When mounting, same-name
    /// conflicts across the entire union reject the batch before any profile
    /// is mutated.
    pub async fn apply_skill_group_union_mount(
        &self,
        group_ids: Vec<String>,
        profile_ids: Vec<String>,
        enabled: bool,
        dry_run: bool,
        yes: bool,
    ) -> AppResult<SkillGroupUnionMountOutcome> {
        if !enabled && !dry_run && !yes {
            return Err(AppError::Validation(
                "skill group unmount requires --yes".to_string(),
            ));
        }
        let group_ids = dedupe_ordered(group_ids);
        let profile_ids = dedupe_ordered(profile_ids);
        if group_ids.is_empty() {
            return Err(AppError::Validation(
                "at least one skill group is required".to_string(),
            ));
        }
        if profile_ids.is_empty() {
            return Err(AppError::Validation(
                "at least one target profile is required".to_string(),
            ));
        }

        let pool = self.db.pool();
        let skill_assets =
            crate::backend::store::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        let sources = crate::backend::store::load_sources_sqlx(pool).await?;
        let profiles = load_profiles_in_order(pool, &profile_ids).await?;

        let mut details = Vec::with_capacity(group_ids.len());
        for group_id in &group_ids {
            let detail =
                crate::backend::store::load_skill_group_detail_sqlx(pool, group_id, &skill_assets)
                    .await?;
            if enabled && !detail.group.enabled {
                return Err(AppError::Validation(format!(
                    "asset group is disabled: {}",
                    detail.group.name
                )));
            }
            details.push(detail);
        }

        let asset_by_id = skill_assets
            .iter()
            .map(|asset| (asset.id.clone(), asset.clone()))
            .collect::<HashMap<_, _>>();
        let mut union_ids = Vec::new();
        let mut seen = BTreeSet::new();
        for detail in &details {
            for member in &detail.members {
                if seen.insert(member.asset_id.clone()) {
                    union_ids.push(member.asset_id.clone());
                }
            }
        }
        let candidates = union_ids
            .iter()
            .filter_map(|asset_id| asset_by_id.get(asset_id).cloned())
            .collect::<Vec<_>>();

        // Union-wide preflight before any symlink/SQLite mutation.
        if enabled {
            super::name_conflicts::ensure_no_asset_name_conflicts(&candidates, &sources)?;
        }

        let source_by_id = sources
            .into_iter()
            .map(|source| (source.id.clone(), source))
            .collect::<HashMap<_, _>>();
        let results = run_profiles_batch(
            pool,
            &profiles,
            &candidates,
            &source_by_id,
            enabled,
            dry_run,
        )
        .await?;
        let groups = details
            .iter()
            .map(|detail| SkillGroupUnionSummary {
                group_id: detail.group.id.clone(),
                group_name: detail.group.name.clone(),
                member_count: detail.members.len(),
            })
            .collect::<Vec<_>>();

        let summary = summarize_profile_outcomes(&results);
        Ok(SkillGroupUnionMountOutcome {
            dry_run,
            enabled,
            group_ids,
            groups,
            requested_count: summary.requested_count,
            updated_count: summary.updated_count,
            error_count: summary.error_count,
            errors: summary.errors,
            results,
        })
    }
}

fn dedupe_ordered(values: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .collect()
}

async fn load_profiles_in_order(
    pool: &sqlx::SqlitePool,
    profile_ids: &[String],
) -> AppResult<Vec<TargetProfile>> {
    let mut profiles = Vec::with_capacity(profile_ids.len());
    for profile_id in profile_ids {
        let profile = crate::backend::application::mounting::profile_ops::load_target_profile_sqlx(
            pool, "default", profile_id,
        )
        .await?
        .ok_or_else(|| AppError::NotFound(format!("profile not found: {profile_id}")))?;
        profiles.push(profile);
    }
    Ok(profiles)
}

async fn run_profiles_batch(
    pool: &sqlx::SqlitePool,
    profiles: &[TargetProfile],
    assets: &[Asset],
    source_by_id: &HashMap<String, Source>,
    enabled: bool,
    dry_run: bool,
) -> AppResult<Vec<SkillBatchProfileOutcome>> {
    let mut results = Vec::with_capacity(profiles.len());
    for profile in profiles {
        let outcome =
            build_profile_outcome(pool, profile, assets, source_by_id, enabled, dry_run).await?;
        results.push(outcome);
    }
    Ok(results)
}

async fn build_profile_outcome(
    pool: &sqlx::SqlitePool,
    profile: &TargetProfile,
    assets: &[Asset],
    source_by_id: &HashMap<String, Source>,
    enabled: bool,
    dry_run: bool,
) -> AppResult<SkillBatchProfileOutcome> {
    let mut results = Vec::new();
    let mut preview = Vec::new();
    let mut errors = Vec::new();
    if dry_run {
        for asset in assets {
            let inspection =
                crate::backend::application::mounting::targeting::inspect_mount(profile, asset)?;
            preview.push(
                crate::backend::application::mounting::mount_ops::asset_mount_status(
                    &asset.id,
                    &profile.id,
                    inspection,
                ),
            );
        }
    } else {
        for asset in assets {
            let item_result = if enabled {
                match source_by_id.get(asset.source_id.as_str()) {
                    Some(source) => {
                        crate::backend::application::mounting::mount_ops::mount_preloaded_asset_mount_record(
                            pool, "default", asset, source, profile,
                        )
                        .await
                    }
                    None => Err(AppError::NotFound(format!(
                        "source not found: {}",
                        asset.source_id
                    ))),
                }
            } else {
                crate::backend::application::mounting::mount_ops::unmount_preloaded_asset_mount_record(
                    pool, "default", asset, profile,
                )
                .await
            };
            match item_result {
                Ok(update) => results.push(update),
                Err(error) => errors.push(SkillMountOperationError {
                    asset_id: asset.id.clone(),
                    asset_name: Some(asset.name.clone()),
                    message: error.to_string(),
                }),
            }
        }
    }
    Ok(SkillBatchProfileOutcome {
        profile_id: profile.id.clone(),
        profile_name: profile.name.clone(),
        asset_ids: assets.iter().map(|asset| asset.id.clone()).collect(),
        requested_count: assets.len(),
        updated_count: results.len(),
        error_count: errors.len(),
        results,
        preview,
        errors,
    })
}

struct ProfileOutcomeSummary {
    requested_count: usize,
    updated_count: usize,
    error_count: usize,
    errors: Vec<SkillMountOperationError>,
}

fn summarize_profile_outcomes(results: &[SkillBatchProfileOutcome]) -> ProfileOutcomeSummary {
    ProfileOutcomeSummary {
        requested_count: results.iter().map(|entry| entry.requested_count).sum(),
        updated_count: results.iter().map(|entry| entry.updated_count).sum(),
        error_count: results.iter().map(|entry| entry.error_count).sum(),
        errors: results
            .iter()
            .flat_map(|entry| entry.errors.clone())
            .collect(),
    }
}

#[cfg(test)]
#[path = "skill_batch_tests.rs"]
mod tests;
