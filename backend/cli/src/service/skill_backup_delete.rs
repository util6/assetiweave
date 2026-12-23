//! CLI orchestration for `aiwc skill backup` and `aiwc skill delete` (#462 / #465).

use anyhow::{Context, Result};
use asset_service::skills::AssetRefParams;
use asset_service::skills::{AssetMount, CatalogAsset, SkillBackupState};
use std::collections::HashMap;

use crate::error::CliError;
use crate::service::resolve::resolve_profile_ref;
use crate::service::skill_actions::ResolvedSkillRefEntry;
use crate::service::CliService;
use crate::view_models::skill_actions::{
    SkillBackupErrorView, SkillBackupFailureView, SkillBackupItemView, SkillBackupViewModel,
    SkillDeleteViewModel,
};

impl CliService {
    /// `aiwc skill backup <SKILL_REF>...`
    pub async fn backup_skills(&self, skill_refs: Vec<String>) -> Result<SkillBackupViewModel> {
        let entries = self.resolve_skill_refs_dedup(&skill_refs).await?;
        if entries.is_empty() {
            return Err(
                CliError::new("INVALID_PARAMETER", "at least one SKILL_REF is required").into(),
            );
        }
        let mut backed_up_entries = Vec::new();
        let mut errors = Vec::new();
        for entry in &entries {
            let asset_id = entry.resolved.asset.asset.id.clone();
            match self
                .app_service
                .skills()
                .backup_skills(vec![asset_id.clone()])
                .await
            {
                Ok(backed_up) => {
                    let matched = backed_up
                        .iter()
                        .find(|catalog| {
                            catalog.asset.id == asset_id
                                || catalog.backup_status.as_ref().is_some_and(|status| {
                                    status
                                        .hidden_asset_ids
                                        .iter()
                                        .any(|hidden| hidden == &asset_id)
                                })
                        })
                        .or_else(|| backed_up.first());
                    match matched {
                        Some(catalog) => backed_up_entries.push((entry, catalog.clone())),
                        None => errors.push(SkillBackupErrorView {
                            requested_ref: entry.requested_ref.clone(),
                            asset_id,
                            message: "backed up skill was copied but not found during rescan"
                                .to_string(),
                        }),
                    }
                }
                Err(error) => errors.push(SkillBackupErrorView {
                    requested_ref: entry.requested_ref.clone(),
                    asset_id,
                    message: error.to_string(),
                }),
            }
        }
        let sources = self.list_sources().await?;
        let source_names = sources
            .into_iter()
            .map(|source| (source.id, source.name))
            .collect::<HashMap<_, _>>();
        let items = backed_up_entries
            .iter()
            .map(|(entry, catalog)| build_backup_item(entry, catalog, &source_names))
            .collect::<Vec<_>>();
        if !errors.is_empty() {
            let failure = SkillBackupFailureView {
                requested_count: entries.len(),
                backed_up_count: items.len(),
                error_count: errors.len(),
                items,
                errors,
            };
            return Err(CliError::new(
                "PARTIAL_FAILURE",
                format!(
                    "skill backup completed with {} error(s); {} of {} skill(s) backed up",
                    failure.error_count, failure.backed_up_count, failure.requested_count
                ),
            )
            .with_hint("review the reported errors and retry")
            .with_details(serde_json::to_value(&failure)?)
            .into());
        }
        Ok(SkillBackupViewModel {
            requested_count: entries.len(),
            backed_up_count: items.len(),
            items,
        })
    }

    /// `aiwc skill delete <SKILL_REF> [--profile <PROFILE_REF>] [--yes] [--unmount] [--dry-run]`
    pub async fn delete_skill(
        &self,
        asset_ref: String,
        profile_ref: Option<String>,
        dry_run: bool,
        yes: bool,
        unmount: bool,
    ) -> Result<SkillDeleteViewModel> {
        if !dry_run && !yes {
            return Err(
                CliError::new("INVALID_PARAMETER", "skill delete requires --yes")
                    .with_hint("re-run with --yes to delete, or add --dry-run to preview")
                    .into(),
            );
        }
        let profile_id = match profile_ref {
            Some(reference) => {
                let profiles = self.list_profiles().await?;
                let profile =
                    resolve_profile_ref(&profiles, &reference).map_err(anyhow::Error::new)?;
                Some(profile.id)
            }
            None => None,
        };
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
            .skills()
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
}

fn build_backup_item(
    entry: &ResolvedSkillRefEntry,
    asset: &CatalogAsset,
    source_names: &HashMap<String, String>,
) -> SkillBackupItemView {
    let source_name = source_names
        .get(&asset.asset.source_id)
        .cloned()
        .unwrap_or_else(|| entry.resolved.source_name.clone());
    SkillBackupItemView {
        requested_ref: entry.requested_ref.clone(),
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
}

fn skill_backup_state_label(state: SkillBackupState) -> String {
    match state {
        SkillBackupState::BackedUp => "backed_up".to_string(),
        SkillBackupState::Downloaded => "downloaded".to_string(),
    }
}
