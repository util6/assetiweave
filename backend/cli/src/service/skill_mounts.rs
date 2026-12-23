//! `aiwc skill mounts` 物理挂载态巡编排（#466）。
//!
//! 只通过 `AppService` 读取/刷新物理挂载扫描结果并解析筛选引用；不直接触碰
//! SQLite 或软链接。`--refresh` 复用
//! `AppService::refresh_asset_mount_statuses(None)` 主动巡检并回写挂载快照。

use anyhow::{Context, Result};
use asset_service::skills::{CatalogAsset, Source, TargetProfile};
use std::collections::{HashMap, HashSet};

use crate::service::resolve::{
    resolve_group_ref, resolve_profile_ref, resolve_skill_ref, source_name_for,
};
use crate::service::CliService;
use crate::view_models::mount_state::status_is_issue;
use crate::view_models::skill_mounts::{SkillMountStatusRow, SkillMountsViewModel};

/// `aiwc skill mounts` 组合筛选与刷新请求。
#[derive(Debug, Clone, Default)]
pub struct SkillMountsQuery {
    pub profile_refs: Vec<String>,
    pub skill_refs: Vec<String>,
    pub group_refs: Vec<String>,
    pub issues_only: bool,
    pub refresh: bool,
}

impl CliService {
    /// 构建 `aiwc skill mounts` 视图：四态巡检 + 可组合筛选 + 可选主动刷新。
    pub async fn list_skill_mounts_view(
        &self,
        query: SkillMountsQuery,
    ) -> Result<SkillMountsViewModel> {
        let assets = self
            .app_service
            .skills()
            .list_skills()
            .await
            .context("failed to list skills")?;
        let raw_assets = self
            .app_service
            .skills()
            .list_raw_skill_assets()
            .await
            .context("failed to list raw skill assets")?;
        let sources = self
            .app_service
            .skills()
            .list_sources()
            .await
            .context("failed to list sources")?;
        let profiles = self.list_profiles().await?;

        let profile_filter = resolve_profile_filter(&profiles, &query.profile_refs)?;
        let skill_filter = resolve_skill_filter(&assets, &sources, &query.skill_refs)?;
        let group_filter = self.resolve_group_filter(&query.group_refs).await?;

        let statuses = if query.refresh {
            self.app_service
                .skills()
                .refresh_asset_mount_statuses(None)
                .await
                .context("failed to refresh asset mount statuses")?
        } else {
            self.app_service
                .skills()
                .list_asset_mount_statuses(None)
                .await
                .context("failed to list asset mount statuses")?
        };

        let skill_by_id = raw_assets
            .iter()
            .map(|asset| (asset.id.as_str(), asset))
            .collect::<HashMap<_, _>>();
        let profile_names = profiles
            .iter()
            .map(|profile| (profile.id.as_str(), profile.name.as_str()))
            .collect::<HashMap<_, _>>();

        let mut rows = Vec::new();
        for status in statuses {
            // 仅展示 Skill 资产行（扫描结果覆盖全部资产类型）。
            let Some(skill) = skill_by_id.get(status.asset_id.as_str()).copied() else {
                continue;
            };
            if let Some(allowed) = &profile_filter {
                if !allowed.contains(&status.profile_id) {
                    continue;
                }
            }
            if let Some(allowed) = &skill_filter {
                if !allowed.contains(&status.asset_id) {
                    continue;
                }
            }
            if let Some(allowed) = &group_filter {
                if !allowed.contains(&status.asset_id) {
                    continue;
                }
            }
            if query.issues_only && !status_is_issue(&status) {
                continue;
            }
            let profile_name = profile_names
                .get(status.profile_id.as_str())
                .copied()
                .unwrap_or(status.profile_id.as_str());
            rows.push(SkillMountStatusRow::from_status(
                &status,
                skill,
                source_name_for(&sources, &skill.source_id),
                profile_name,
            ));
        }
        rows.sort_by(|left, right| {
            left.profile_id
                .cmp(&right.profile_id)
                .then_with(|| {
                    left.skill_name
                        .to_lowercase()
                        .cmp(&right.skill_name.to_lowercase())
                })
                .then_with(|| left.skill_name.cmp(&right.skill_name))
                .then_with(|| left.asset_id.cmp(&right.asset_id))
        });
        Ok(SkillMountsViewModel { rows })
    }

    async fn resolve_group_filter(&self, refs: &[String]) -> Result<Option<HashSet<String>>> {
        if refs.is_empty() {
            return Ok(None);
        }
        let groups = self
            .app_service
            .skills()
            .list_skill_groups()
            .await
            .context("failed to list skill groups")?;
        let mut allowed = HashSet::new();
        for reference in refs {
            let detail = resolve_group_ref(&groups, reference).map_err(anyhow::Error::new)?;
            for member in detail.members {
                allowed.insert(member.asset_id);
            }
        }
        Ok(Some(allowed))
    }
}

fn resolve_profile_filter(
    profiles: &[TargetProfile],
    refs: &[String],
) -> Result<Option<HashSet<String>>> {
    if refs.is_empty() {
        return Ok(None);
    }
    let mut allowed = HashSet::new();
    for reference in refs {
        let profile = resolve_profile_ref(profiles, reference).map_err(anyhow::Error::new)?;
        allowed.insert(profile.id);
    }
    Ok(Some(allowed))
}

fn resolve_skill_filter(
    assets: &[CatalogAsset],
    sources: &[Source],
    refs: &[String],
) -> Result<Option<HashSet<String>>> {
    if refs.is_empty() {
        return Ok(None);
    }
    let mut allowed = HashSet::new();
    for reference in refs {
        let resolved = resolve_skill_ref(assets, sources, reference).map_err(anyhow::Error::new)?;
        allowed.insert(resolved.asset.asset.id);
    }
    Ok(Some(allowed))
}
