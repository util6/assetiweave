//! Multi-skill x multi-profile batch mount/unmount orchestration (#462 / #465).
//!
//! These additive `AppService` entry points keep the existing single-asset and
//! single-group APIs untouched while providing:
//! - all-profile preflight (profile lookup + shared same-name conflict check)
//!   before the first filesystem or SQLite mutation on any target profile;
//! - read-only `dry_run` previews that never create/remove symlinks or write
//!   mount intents;
//! - structured per-profile outcomes with deterministic counts and errors.

use crate::catalog::{Asset, AssetKind, Source};
use crate::mounting::TargetProfile;
#[cfg(test)]
use crate::test_support::AppService;
use std::collections::{BTreeSet, HashMap};

use crate::mounting::{
    SkillBatchMountOutcome, SkillBatchProfileOutcome, SkillGroupUnionMountOutcome,
    SkillGroupUnionSummary, SkillMountOperationError,
};
use crate::service::SkillsService;
use asset_core::contracts::{AppError, AppResult};

impl SkillsService {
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

        let pool = self.kernel.pool();
        let all_assets = crate::catalog::asset_repo::load_assets_sqlx(pool, None).await?;
        let asset_by_id = all_assets
            .iter()
            .map(|asset| (asset.id.as_str(), asset))
            .collect::<HashMap<_, _>>();
        let mut candidates = Vec::with_capacity(asset_ids.len());
        for asset_id in &asset_ids {
            let asset = asset_by_id
                .get(asset_id.as_str())
                .copied()
                .ok_or_else(|| AppError::NotFound(format!("asset not found: {asset_id}")))?;
            if asset.kind != AssetKind::Skill {
                return Err(AppError::Validation(format!(
                    "only skill assets can be mounted in a batch: {asset_id}"
                )));
            }
            candidates.push(asset.clone());
        }
        let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
        let profiles = load_profiles_in_order(pool, &profile_ids).await?;

        // Fail-fast preflight: shared same-name check runs over the complete
        // candidate set before touching ANY target profile.
        if enabled {
            super::name_conflicts::ensure_no_asset_name_conflicts(&candidates, &sources)?;
        }

        let results = run_profiles_batch(
            pool,
            &profiles,
            &candidates,
            &all_assets,
            &sources,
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

        let pool = self.kernel.pool();
        let profiles = load_profiles_in_order(pool, &profile_ids).await?;
        let all_assets = crate::catalog::asset_repo::load_assets_sqlx(pool, None).await?;
        let asset_by_id = all_assets
            .iter()
            .map(|asset| (asset.id.as_str(), asset))
            .collect::<HashMap<_, _>>();
        let all_sources = if dry_run {
            Vec::new()
        } else {
            crate::catalog::source_repo::load_sources_sqlx(pool).await?
        };

        let mut per_profile_assets = Vec::with_capacity(profiles.len());
        let mut per_profile_orphans = Vec::with_capacity(profiles.len());
        for profile in &profiles {
            let enabled_mounts = crate::mounting::mount_repo::load_enabled_asset_mounts_sqlx(
                pool,
                Some(&profile.id),
            )
            .await?;
            let mut assets = Vec::new();
            let mut orphan_errors = Vec::new();
            for mount in enabled_mounts {
                match asset_by_id.get(mount.asset_id.as_str()) {
                    Some(&asset) if asset.kind == AssetKind::Skill => assets.push(asset),
                    Some(_) => {}
                    None => orphan_errors.push(SkillMountOperationError {
                        asset_id: mount.asset_id.clone(),
                        asset_name: None,
                        message: format!("asset not found: {}", mount.asset_id),
                    }),
                }
            }
            per_profile_assets.push(assets);
            per_profile_orphans.push(orphan_errors);
        }

        let mut results = Vec::with_capacity(profiles.len());
        if dry_run {
            for (profile, assets) in profiles.iter().zip(per_profile_assets.iter()) {
                let mut outcome = build_dry_run_profile_outcome(profile, assets)?;
                let orphan_errors = per_profile_orphans[results.len()].clone();
                outcome.requested_count += orphan_errors.len();
                outcome.error_count += orphan_errors.len();
                outcome.errors.extend(orphan_errors);
                results.push(outcome);
            }
        } else {
            let plans = profiles
                .iter()
                .zip(per_profile_assets.iter())
                .map(|(profile, assets)| super::batch_apply::ProfileBatchPlan {
                    profile,
                    unmount_assets: assets.clone(),
                    mount_assets: Vec::new(),
                })
                .collect::<Vec<_>>();
            let applied = super::batch_apply::execute_multi_profile_batch(
                pool,
                &plans,
                &all_assets,
                &all_sources,
                |_, _, _| Ok(()),
            )
            .await?;

            for (((profile, assets), orphan_errors), batch_outcome) in profiles
                .iter()
                .zip(per_profile_assets)
                .zip(per_profile_orphans)
                .zip(applied)
            {
                let mut errors: Vec<SkillMountOperationError> = batch_outcome
                    .errors
                    .into_iter()
                    .map(|err| SkillMountOperationError {
                        asset_id: err.asset_id,
                        asset_name: err.asset_name,
                        message: err.message,
                    })
                    .collect();
                errors.extend(orphan_errors);
                let requested_count = batch_outcome.updates.len() + errors.len();
                results.push(SkillBatchProfileOutcome {
                    profile_id: profile.id.clone(),
                    profile_name: profile.name.clone(),
                    asset_ids: assets.iter().map(|asset| asset.id.clone()).collect(),
                    requested_count,
                    updated_count: batch_outcome.updates.len(),
                    error_count: errors.len(),
                    results: batch_outcome.updates,
                    preview: Vec::new(),
                    errors,
                });
            }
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

        let pool = self.kernel.pool();
        let skill_assets =
            crate::catalog::asset_repo::load_assets_sqlx(pool, Some(AssetKind::Skill)).await?;
        let sources = crate::catalog::source_repo::load_sources_sqlx(pool).await?;
        let profiles = load_profiles_in_order(pool, &profile_ids).await?;

        let mut details = Vec::with_capacity(group_ids.len());
        for group_id in &group_ids {
            let detail = crate::catalog::group_repo::load_skill_group_detail_sqlx(
                pool,
                group_id,
                &skill_assets,
            )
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

        let results = run_profiles_batch(
            pool,
            &profiles,
            &candidates,
            &skill_assets,
            &sources,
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
        let profile = crate::mounting::profile_ops::load_target_profile_sqlx(pool, profile_id)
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
    all_assets: &[Asset],
    all_sources: &[Source],
    enabled: bool,
    dry_run: bool,
) -> AppResult<Vec<SkillBatchProfileOutcome>> {
    if dry_run {
        let mut results = Vec::with_capacity(profiles.len());
        let asset_refs: Vec<&Asset> = assets.iter().collect();
        for profile in profiles {
            results.push(build_dry_run_profile_outcome(profile, &asset_refs)?);
        }
        return Ok(results);
    }

    let source_by_id: HashMap<&str, &Source> = all_sources
        .iter()
        .map(|source| (source.id.as_str(), source))
        .collect();
    let mut missing_source_errors: HashMap<String, Vec<SkillMountOperationError>> = HashMap::new();
    let mut plans = Vec::with_capacity(profiles.len());
    for profile in profiles {
        if enabled {
            let mut mount_assets = Vec::new();
            let mut profile_missing = Vec::new();
            for asset in assets {
                match source_by_id.get(asset.source_id.as_str()) {
                    Some(&source) => mount_assets.push((asset, source)),
                    None => profile_missing.push(SkillMountOperationError {
                        asset_id: asset.id.clone(),
                        asset_name: Some(asset.name.clone()),
                        message: format!("source not found: {}", asset.source_id),
                    }),
                }
            }
            missing_source_errors.insert(profile.id.clone(), profile_missing);
            plans.push(super::batch_apply::ProfileBatchPlan {
                profile,
                unmount_assets: Vec::new(),
                mount_assets,
            });
        } else {
            plans.push(super::batch_apply::ProfileBatchPlan {
                profile,
                unmount_assets: assets.iter().collect(),
                mount_assets: Vec::new(),
            });
        }
    }

    let applied = super::batch_apply::execute_multi_profile_batch(
        pool,
        &plans,
        all_assets,
        all_sources,
        |_, _, _| Ok(()),
    )
    .await?;

    let mut results = Vec::with_capacity(profiles.len());
    for (profile, batch_outcome) in profiles.iter().zip(applied) {
        let mut errors: Vec<SkillMountOperationError> = batch_outcome
            .errors
            .into_iter()
            .map(|err| SkillMountOperationError {
                asset_id: err.asset_id,
                asset_name: err.asset_name,
                message: err.message,
            })
            .collect();
        if let Some(missing) = missing_source_errors.remove(&profile.id) {
            errors.extend(missing);
        }
        results.push(SkillBatchProfileOutcome {
            profile_id: profile.id.clone(),
            profile_name: profile.name.clone(),
            asset_ids: assets.iter().map(|asset| asset.id.clone()).collect(),
            requested_count: assets.len(),
            updated_count: batch_outcome.updates.len(),
            error_count: errors.len(),
            results: batch_outcome.updates,
            preview: Vec::new(),
            errors,
        });
    }
    Ok(results)
}

fn build_dry_run_profile_outcome(
    profile: &TargetProfile,
    assets: &[&Asset],
) -> AppResult<SkillBatchProfileOutcome> {
    let mut preview = Vec::with_capacity(assets.len());
    for asset in assets {
        let inspection = crate::mounting::targeting::inspect_mount(profile, asset)?;
        preview.push(crate::mounting::mount_ops::asset_mount_status(
            &asset.id,
            &profile.id,
            inspection,
        ));
    }
    Ok(SkillBatchProfileOutcome {
        profile_id: profile.id.clone(),
        profile_name: profile.name.clone(),
        asset_ids: assets.iter().map(|asset| asset.id.clone()).collect(),
        requested_count: assets.len(),
        updated_count: 0,
        error_count: 0,
        results: Vec::new(),
        preview,
        errors: Vec::new(),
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
