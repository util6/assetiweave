//! CLI orchestration for `aiwc skill` action commands (#462 / #465).
//!
//! Resolves friendly skill/group/profile references through the shared T02
//! resolvers and delegates every mutation to `AppService` (never touching
//! SQLite or symlinks directly). Results are mapped into dual-mode view models.

use anyhow::{Context, Result};
use asset_core::application::AssetRefParams;
use asset_core::domain::{
    AssetGroupDetail, AssetMount, AssetMountStatus, PhysicalMountStateDto, SkillBackupState,
    TargetProfile,
};
use std::collections::{BTreeSet, HashMap};

use crate::error::CliError;
use crate::service::resolve::{
    resolve_group_ref, resolve_profile_ref, resolve_skill_ref, ResolvedSkillRef,
};
use crate::service::CliService;
use crate::view_models::skill_actions::{
    SkillActionErrorView, SkillBackupItemView, SkillBackupViewModel, SkillDeleteViewModel,
    SkillGroupMountViewModel, SkillGroupSummaryView, SkillMountItemView, SkillMountTargetView,
    SkillMountViewModel,
};

struct ResolvedSkillRefEntry {
    requested_ref: String,
    resolved: ResolvedSkillRef,
}

struct SkillIdentity {
    name: String,
    source_id: String,
    source_name: String,
}

impl CliService {
    /// `aiwc skill mount <SKILL_REF>... --profile <PROFILE_REF>...`
    pub async fn mount_skills(
        &self,
        skill_refs: Vec<String>,
        profile_refs: Vec<String>,
        dry_run: bool,
    ) -> Result<SkillMountViewModel> {
        let entries = self.resolve_skill_refs_dedup(&skill_refs).await?;
        if entries.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "at least one SKILL_REF is required").into(),
            );
        }
        let profiles = self.resolve_profile_refs_dedup(&profile_refs).await?;
        let asset_ids = entries
            .iter()
            .map(|entry| entry.resolved.asset.asset.id.clone())
            .collect::<Vec<_>>();
        let profile_ids = profiles
            .iter()
            .map(|profile| profile.id.clone())
            .collect::<Vec<_>>();
        let outcome = self
            .app_service
            .apply_skill_batch_mount(asset_ids, profile_ids, true, dry_run)
            .await
            .context("failed to mount skills")?;
        let identities = skill_identity_map_from_resolved(&entries);
        Ok(build_mount_view("mount", &outcome, &identities))
    }

    /// `aiwc skill unmount <SKILL_REF>... --profile <PROFILE_REF>...` or
    /// `aiwc skill unmount --all --profile ... --yes`.
    pub async fn unmount_skills(
        &self,
        skill_refs: Vec<String>,
        profile_refs: Vec<String>,
        all: bool,
        yes: bool,
        dry_run: bool,
    ) -> Result<SkillMountViewModel> {
        if all {
            if !skill_refs.is_empty() {
                return Err(CliError::new(
                    "INVALID_PARAMETER",
                    "skill unmount --all cannot be combined with explicit skill references",
                )
                .into());
            }
            if !dry_run && !yes {
                return Err(CliError::new(
                    "INVALID_PARAMETER",
                    "skill unmount --all requires --yes",
                )
                .with_hint(
                    "re-run with --yes to clear all managed mounts, or add --dry-run to preview",
                )
                .into());
            }
            let profiles = self.resolve_profile_refs_dedup(&profile_refs).await?;
            let profile_ids = profiles
                .iter()
                .map(|profile| profile.id.clone())
                .collect::<Vec<_>>();
            let outcome = self
                .app_service
                .unmount_all_managed_skill_mounts(profile_ids, dry_run, yes)
                .await
                .context("failed to unmount all managed mounts")?;
            let identities = self.load_skill_identity_map().await?;
            return Ok(build_mount_view("unmount_all", &outcome, &identities));
        }
        if skill_refs.is_empty() {
            return Err(CliError::new(
                "INVALID_PARAMETER",
                "skill unmount requires at least one SKILL_REF or --all",
            )
            .into());
        }
        let entries = self.resolve_skill_refs_dedup(&skill_refs).await?;
        let profiles = self.resolve_profile_refs_dedup(&profile_refs).await?;
        let asset_ids = entries
            .iter()
            .map(|entry| entry.resolved.asset.asset.id.clone())
            .collect::<Vec<_>>();
        let profile_ids = profiles
            .iter()
            .map(|profile| profile.id.clone())
            .collect::<Vec<_>>();
        let outcome = self
            .app_service
            .apply_skill_batch_mount(asset_ids, profile_ids, false, dry_run)
            .await
            .context("failed to unmount skills")?;
        let identities = skill_identity_map_from_resolved(&entries);
        Ok(build_mount_view("unmount", &outcome, &identities))
    }

    /// `aiwc skill group mount <GROUP_REF>... --profile <PROFILE_REF>...`
    pub async fn mount_skill_groups(
        &self,
        group_refs: Vec<String>,
        profile_refs: Vec<String>,
        dry_run: bool,
    ) -> Result<SkillGroupMountViewModel> {
        let groups = self.resolve_group_refs_dedup(&group_refs).await?;
        if groups.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "at least one GROUP_REF is required").into(),
            );
        }
        let profiles = self.resolve_profile_refs_dedup(&profile_refs).await?;
        let group_ids = groups
            .iter()
            .map(|detail| detail.group.id.clone())
            .collect::<Vec<_>>();
        let profile_ids = profiles
            .iter()
            .map(|profile| profile.id.clone())
            .collect::<Vec<_>>();
        let outcome = self
            .app_service
            .apply_skill_group_union_mount(group_ids, profile_ids, true, dry_run, false)
            .await
            .context("failed to mount skill groups")?;
        let identities = self.load_skill_identity_map().await?;
        Ok(build_group_mount_view("group_mount", &outcome, &identities))
    }

    /// `aiwc skill group unmount <GROUP_REF>... --profile <PROFILE_REF>...`
    pub async fn unmount_skill_groups(
        &self,
        group_refs: Vec<String>,
        profile_refs: Vec<String>,
        yes: bool,
        dry_run: bool,
    ) -> Result<SkillGroupMountViewModel> {
        if !dry_run && !yes {
            return Err(
                CliError::new("INVALID_PARAMETER", "skill group unmount requires --yes")
                    .with_hint(
                        "re-run with --yes to unmount group members, or add --dry-run to preview",
                    )
                    .into(),
            );
        }
        let groups = self.resolve_group_refs_dedup(&group_refs).await?;
        if groups.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "at least one GROUP_REF is required").into(),
            );
        }
        let profiles = self.resolve_profile_refs_dedup(&profile_refs).await?;
        let group_ids = groups
            .iter()
            .map(|detail| detail.group.id.clone())
            .collect::<Vec<_>>();
        let profile_ids = profiles
            .iter()
            .map(|profile| profile.id.clone())
            .collect::<Vec<_>>();
        let outcome = self
            .app_service
            .apply_skill_group_union_mount(group_ids, profile_ids, false, dry_run, yes)
            .await
            .context("failed to unmount skill groups")?;
        let identities = self.load_skill_identity_map().await?;
        Ok(build_group_mount_view(
            "group_unmount",
            &outcome,
            &identities,
        ))
    }

    /// `aiwc skill backup <SKILL_REF>...`
    pub async fn backup_skills(&self, skill_refs: Vec<String>) -> Result<SkillBackupViewModel> {
        let entries = self.resolve_skill_refs_dedup(&skill_refs).await?;
        if entries.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "at least one SKILL_REF is required").into(),
            );
        }
        let asset_ids = entries
            .iter()
            .map(|entry| entry.resolved.asset.asset.id.clone())
            .collect::<Vec<_>>();
        let backed_up = self
            .app_service
            .backup_skills(asset_ids.clone())
            .await
            .context("failed to backup skills")?;
        let sources = self.list_sources().await?;
        let source_names = sources
            .into_iter()
            .map(|source| (source.id, source.name))
            .collect::<HashMap<_, _>>();
        let items = backed_up
            .iter()
            .enumerate()
            .map(|(index, asset)| {
                let entry = entries.get(index);
                let requested_ref = entry
                    .map(|entry| entry.requested_ref.clone())
                    .unwrap_or_default();
                let source_name = source_names
                    .get(&asset.asset.source_id)
                    .cloned()
                    .or_else(|| entry.map(|entry| entry.resolved.source_name.clone()))
                    .unwrap_or_else(|| asset.asset.source_id.clone());
                SkillBackupItemView {
                    requested_ref,
                    asset_id: asset.asset.id.clone(),
                    name: asset.asset.name.clone(),
                    source_id: asset.asset.source_id.clone(),
                    source_name,
                    display_path: asset.display_path.clone(),
                    backup_state: asset
                        .backup_status
                        .as_ref()
                        .map(|status| skill_backup_state_label(status.state)),
                    display_backup_path: asset
                        .backup_status
                        .as_ref()
                        .and_then(|status| status.display_backup_path.clone()),
                }
            })
            .collect::<Vec<_>>();
        Ok(SkillBackupViewModel {
            requested_count: asset_ids.len(),
            backed_up_count: backed_up.len(),
            items,
        })
    }

    /// `aiwc skill delete <SKILL_REF> [--yes] [--unmount] [--dry-run]`
    pub async fn delete_skill(
        &self,
        asset_ref: String,
        profile_id: Option<String>,
        dry_run: bool,
        yes: bool,
        unmount: bool,
    ) -> Result<SkillDeleteViewModel> {
        if !dry_run && !yes {
            return Err(
                CliError::new("INVALID_PARAMETER", "skill.delete requires --yes")
                    .with_hint("re-run with --yes to delete, or add --dry-run to preview")
                    .into(),
            );
        }
        let entries = self.resolve_skill_refs_dedup(&[asset_ref]).await?;
        let entry = entries.into_iter().next().ok_or_else(|| {
            CliError::new(
                "INVALID_PARAMETER",
                "skill reference is required for delete",
            )
        })?;
        let asset = &entry.resolved.asset.asset;
        let params = AssetRefParams {
            asset_ref: asset.id.clone(),
            profile_id,
            dry_run,
            yes,
            unmount,
        };
        let value = self
            .app_service
            .delete_skill(params)
            .await
            .context("failed to delete skill")?;
        let deleted = value
            .get("deleted")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(!dry_run);
        let enabled_mounts = value
            .get("enabled_mounts")
            .and_then(|mounts| serde_json::from_value::<Vec<AssetMount>>(mounts.clone()).ok())
            .unwrap_or_default();
        Ok(SkillDeleteViewModel {
            dry_run,
            deleted,
            asset_id: asset.id.clone(),
            asset_name: asset.name.clone(),
            source_id: asset.source_id.clone(),
            source_name: entry.resolved.source_name,
            display_path: entry.resolved.asset.display_path,
            unmount,
            enabled_mounts,
        })
    }

    async fn resolve_skill_refs_dedup(
        &self,
        references: &[String],
    ) -> Result<Vec<ResolvedSkillRefEntry>> {
        let assets = self
            .app_service
            .list_skills()
            .await
            .context("failed to list skills")?;
        let sources = self
            .app_service
            .list_sources()
            .await
            .context("failed to list sources")?;
        let mut seen = BTreeSet::new();
        let mut entries = Vec::new();
        for reference in references {
            let resolved =
                resolve_skill_ref(&assets, &sources, reference).map_err(anyhow::Error::new)?;
            if seen.insert(resolved.asset.asset.id.clone()) {
                entries.push(ResolvedSkillRefEntry {
                    requested_ref: reference.clone(),
                    resolved,
                });
            }
        }
        Ok(entries)
    }

    pub(super) async fn resolve_group_refs_dedup(
        &self,
        references: &[String],
    ) -> Result<Vec<AssetGroupDetail>> {
        let groups = self
            .app_service
            .list_skill_groups()
            .await
            .context("failed to list skill groups")?;
        let mut seen = BTreeSet::new();
        let mut details = Vec::new();
        for reference in references {
            let detail = resolve_group_ref(&groups, reference).map_err(anyhow::Error::new)?;
            if seen.insert(detail.group.id.clone()) {
                details.push(detail);
            }
        }
        Ok(details)
    }

    async fn resolve_profile_refs_dedup(
        &self,
        references: &[String],
    ) -> Result<Vec<TargetProfile>> {
        let profiles = self.list_profiles().await?;
        let mut seen = BTreeSet::new();
        let mut resolved = Vec::new();
        for reference in references {
            let profile = resolve_profile_ref(&profiles, reference).map_err(anyhow::Error::new)?;
            if seen.insert(profile.id.clone()) {
                resolved.push(profile);
            }
        }
        Ok(resolved)
    }

    async fn load_skill_identity_map(&self) -> Result<HashMap<String, SkillIdentity>> {
        let assets = self
            .app_service
            .list_skills()
            .await
            .context("failed to list skills")?;
        let sources = self
            .app_service
            .list_sources()
            .await
            .context("failed to list sources")?;
        let source_names = sources
            .into_iter()
            .map(|source| (source.id, source.name))
            .collect::<HashMap<_, _>>();
        Ok(assets
            .into_iter()
            .map(|catalog| {
                let asset = catalog.asset;
                let source_name = source_names
                    .get(&asset.source_id)
                    .cloned()
                    .unwrap_or_else(|| asset.source_id.clone());
                (
                    asset.id.clone(),
                    SkillIdentity {
                        name: asset.name,
                        source_id: asset.source_id,
                        source_name,
                    },
                )
            })
            .collect())
    }
}

fn skill_identity_map_from_resolved(
    entries: &[ResolvedSkillRefEntry],
) -> HashMap<String, SkillIdentity> {
    entries
        .iter()
        .map(|entry| {
            (
                entry.resolved.asset.asset.id.clone(),
                SkillIdentity {
                    name: entry.resolved.asset.asset.name.clone(),
                    source_id: entry.resolved.asset.asset.source_id.clone(),
                    source_name: entry.resolved.source_name.clone(),
                },
            )
        })
        .collect()
}

fn build_mount_view(
    action: &str,
    outcome: &asset_core::domain::SkillBatchMountOutcome,
    identities: &HashMap<String, SkillIdentity>,
) -> SkillMountViewModel {
    SkillMountViewModel {
        action: action.to_string(),
        dry_run: outcome.dry_run,
        enabled: outcome.enabled,
        requested_count: outcome.requested_count,
        updated_count: outcome.updated_count,
        error_count: outcome.error_count,
        results: outcome
            .results
            .iter()
            .map(|entry| build_target_view(entry, identities))
            .collect(),
        errors: build_error_views(&outcome.errors, identities),
    }
}

fn build_group_mount_view(
    action: &str,
    outcome: &asset_core::domain::SkillGroupUnionMountOutcome,
    identities: &HashMap<String, SkillIdentity>,
) -> SkillGroupMountViewModel {
    SkillGroupMountViewModel {
        action: action.to_string(),
        dry_run: outcome.dry_run,
        enabled: outcome.enabled,
        group_ids: outcome.group_ids.clone(),
        groups: outcome
            .groups
            .iter()
            .map(|group| SkillGroupSummaryView {
                group_id: group.group_id.clone(),
                group_name: group.group_name.clone(),
                member_count: group.member_count,
            })
            .collect(),
        requested_count: outcome.requested_count,
        updated_count: outcome.updated_count,
        error_count: outcome.error_count,
        results: outcome
            .results
            .iter()
            .map(|entry| build_target_view(entry, identities))
            .collect(),
        errors: build_error_views(&outcome.errors, identities),
    }
}

fn build_target_view(
    outcome: &asset_core::domain::SkillBatchProfileOutcome,
    identities: &HashMap<String, SkillIdentity>,
) -> SkillMountTargetView {
    let mut items = Vec::new();
    if !outcome.preview.is_empty() || outcome.results.is_empty() {
        for status in &outcome.preview {
            items.push(mount_item_from_status(status, None, identities));
        }
    } else {
        for update in &outcome.results {
            items.push(mount_item_from_status(
                &update.status,
                Some(update.mount.enabled),
                identities,
            ));
        }
    }
    SkillMountTargetView {
        profile_id: outcome.profile_id.clone(),
        profile_name: outcome.profile_name.clone(),
        requested_count: outcome.requested_count,
        updated_count: outcome.updated_count,
        error_count: outcome.error_count,
        items,
        errors: build_error_views(&outcome.errors, identities),
    }
}

fn build_error_views(
    errors: &[asset_core::domain::SkillMountOperationError],
    identities: &HashMap<String, SkillIdentity>,
) -> Vec<SkillActionErrorView> {
    errors
        .iter()
        .map(|error| SkillActionErrorView {
            asset_id: error.asset_id.clone(),
            asset_name: error.asset_name.clone().or_else(|| {
                identities
                    .get(&error.asset_id)
                    .map(|identity| identity.name.clone())
            }),
            message: error.message.clone(),
        })
        .collect()
}

fn mount_item_from_status(
    status: &AssetMountStatus,
    mount_enabled: Option<bool>,
    identities: &HashMap<String, SkillIdentity>,
) -> SkillMountItemView {
    let identity = identities.get(&status.asset_id);
    SkillMountItemView {
        asset_id: status.asset_id.clone(),
        asset_name: identity
            .map(|identity| identity.name.clone())
            .unwrap_or_else(|| status.asset_id.clone()),
        source_id: identity
            .map(|identity| identity.source_id.clone())
            .unwrap_or_default(),
        source_name: identity
            .map(|identity| identity.source_name.clone())
            .unwrap_or_default(),
        target_path: status.target_path.clone(),
        display_target_path: status.display_target_path.clone(),
        state: physical_state_label(status.state).to_string(),
        mount_enabled,
        linked_source: status.linked_source.clone(),
        display_linked_source: status.display_linked_source.clone(),
    }
}

fn physical_state_label(state: PhysicalMountStateDto) -> &'static str {
    match state {
        PhysicalMountStateDto::Mounted => "mounted",
        PhysicalMountStateDto::NotMounted => "not_mounted",
        PhysicalMountStateDto::Conflict => "conflict",
        PhysicalMountStateDto::Broken => "broken",
    }
}

fn skill_backup_state_label(state: SkillBackupState) -> String {
    match state {
        SkillBackupState::BackedUp => "backed_up".to_string(),
        SkillBackupState::Downloaded => "downloaded".to_string(),
    }
}
