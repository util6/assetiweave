//! CLI 编排层的 Skill / Profile 观测与统一引用解析入口（#462 / #464）。
//!
//! 只通过进程内 `AppService` 读取只读快照，不直接触碰 SQLite 或文件系统；
//! 纯解析规则集中在 `service::resolve`，这里负责加载数据、应用过滤并组装
//! 双模式视图模型。

use anyhow::{Context, Result};
use asset_core::domain::{AssetGroupDetail, CatalogAsset, Source, SourceOrigin, TargetProfile};
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::service::resolve::{
    app_kind_label, resolve_group_ref, resolve_profile_ref, resolve_skill_ref, resolve_source_ref,
    source_name_for, ResolvedSkillRef,
};
use crate::service::CliService;
use crate::view_models::profile::{
    deployment_strategy_label, ProfileListRow, ProfileListViewModel,
};
use crate::view_models::skill::{
    SkillGroupRefView, SkillListRow, SkillListViewModel, SkillMountedProfileView,
};

/// `aiwc skill list` 的组合过滤条件（AND 语义；`sources` 内为 OR）。
#[derive(Debug, Clone, Default)]
pub struct SkillListQuery {
    pub sources: Vec<String>,
    pub group: Option<String>,
    pub origin: Option<SourceOrigin>,
    pub query: Option<String>,
}

/// 统一引用解析与观测视图的 CLI 编排能力。
impl CliService {
    #[allow(dead_code)] // 供 T03/T04/T05 写命令复用统一引用解析。
    /// 解析 Skill 引用（精确 ID → 唯一前缀 ≥6 → `source:name` → 唯一裸名称）。
    pub async fn resolve_skill_ref(&self, reference: &str) -> Result<ResolvedSkillRef> {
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
        resolve_skill_ref(&assets, &sources, reference).map_err(anyhow::Error::new)
    }

    #[allow(dead_code)] // 供 T03/T04/T05 写命令复用统一引用解析。
    /// 解析资产分组引用（精确 ID → 不区分大小写的唯一名称）。
    pub async fn resolve_group_ref(&self, reference: &str) -> Result<AssetGroupDetail> {
        let groups = self
            .app_service
            .list_skill_groups()
            .await
            .context("failed to list skill groups")?;
        resolve_group_ref(&groups, reference).map_err(anyhow::Error::new)
    }

    #[allow(dead_code)] // 供 T03/T04/T05 写命令复用统一引用解析。
    /// 解析来源引用（精确来源 ID → 不区分大小写的唯一来源名）。
    pub async fn resolve_source_ref(&self, reference: &str) -> Result<Source> {
        let sources = self
            .app_service
            .list_sources()
            .await
            .context("failed to list sources")?;
        resolve_source_ref(&sources, reference).map_err(anyhow::Error::new)
    }

    #[allow(dead_code)] // 供 T03/T04/T05 写命令复用统一引用解析。
    /// 解析目标 Profile 引用（精确 Profile ID → 唯一 app_kind 或不区分大小写名称）。
    pub async fn resolve_profile_ref(&self, reference: &str) -> Result<TargetProfile> {
        let profiles = self.list_profiles().await?;
        resolve_profile_ref(&profiles, reference).map_err(anyhow::Error::new)
    }

    /// 构建 `aiwc skill list` 视图：多来源/分组/来源类型/关键字组合过滤与摘要投影。
    pub async fn list_skill_view(&self, query: SkillListQuery) -> Result<SkillListViewModel> {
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
        let groups = self
            .app_service
            .list_skill_groups()
            .await
            .context("failed to list skill groups")?;
        let mounts = self
            .app_service
            .list_asset_mounts(None)
            .await
            .context("failed to list asset mounts")?;
        let profiles = self.list_profiles().await?;

        let source_filter = if query.sources.is_empty() {
            None
        } else {
            let mut ids = BTreeSet::new();
            for reference in &query.sources {
                let source = resolve_source_ref(&sources, reference).map_err(anyhow::Error::new)?;
                ids.insert(source.id);
            }
            Some(ids)
        };
        let group_member_filter = match query.group.as_deref() {
            Some(reference) => {
                let detail = resolve_group_ref(&groups, reference).map_err(anyhow::Error::new)?;
                Some(
                    detail
                        .members
                        .into_iter()
                        .map(|member| member.asset_id)
                        .collect::<HashSet<_>>(),
                )
            }
            None => None,
        };
        let keyword = query
            .query
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase);

        let sources_by_id = sources
            .iter()
            .map(|source| (source.id.as_str(), source))
            .collect::<HashMap<_, _>>();
        let profiles_by_id = profiles
            .iter()
            .map(|profile| (profile.id.as_str(), profile))
            .collect::<HashMap<_, _>>();

        let mut groups_by_asset = HashMap::<String, Vec<SkillGroupRefView>>::new();
        for detail in &groups {
            for member in &detail.members {
                groups_by_asset
                    .entry(member.asset_id.clone())
                    .or_default()
                    .push(SkillGroupRefView {
                        id: detail.group.id.clone(),
                        name: detail.group.name.clone(),
                    });
            }
        }
        for entries in groups_by_asset.values_mut() {
            entries.sort_by(|left, right| {
                left.name
                    .to_lowercase()
                    .cmp(&right.name.to_lowercase())
                    .then_with(|| left.id.cmp(&right.id))
            });
        }

        let mut mounts_by_asset = HashMap::<String, Vec<SkillMountedProfileView>>::new();
        for mount in mounts.iter().filter(|mount| mount.enabled) {
            let profile_name = profiles_by_id
                .get(mount.profile_id.as_str())
                .map(|profile| profile.name.clone())
                .unwrap_or_else(|| mount.profile_id.clone());
            mounts_by_asset
                .entry(mount.asset_id.clone())
                .or_default()
                .push(SkillMountedProfileView {
                    id: mount.profile_id.clone(),
                    name: profile_name,
                    enabled: mount.enabled,
                });
        }
        for entries in mounts_by_asset.values_mut() {
            entries.sort_by(|left, right| {
                left.id
                    .cmp(&right.id)
                    .then_with(|| left.name.cmp(&right.name))
            });
        }

        let mut filtered = assets
            .iter()
            .filter(|item| {
                matches_skill_filters(
                    item,
                    &source_filter,
                    &group_member_filter,
                    query.origin,
                    keyword.as_deref(),
                    &sources_by_id,
                )
            })
            .collect::<Vec<_>>();
        filtered.sort_by(|left, right| {
            left.asset
                .name
                .to_lowercase()
                .cmp(&right.asset.name.to_lowercase())
                .then_with(|| left.asset.id.cmp(&right.asset.id))
        });

        let rows = filtered
            .into_iter()
            .map(|item| SkillListRow {
                id: item.asset.id.clone(),
                name: item.asset.name.clone(),
                source_id: item.asset.source_id.clone(),
                source_name: source_name_for(&sources, &item.asset.source_id),
                description: item.asset.description.clone(),
                display_path: item.display_path.clone(),
                groups: groups_by_asset
                    .get(item.asset.id.as_str())
                    .cloned()
                    .unwrap_or_default(),
                mounted_profiles: mounts_by_asset
                    .get(item.asset.id.as_str())
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect::<Vec<_>>();
        Ok(SkillListViewModel { rows })
    }

    /// 构建 `aiwc profile list` 视图：持久化真实 Profile + 展示路径 + 已挂载 Skill 数。
    pub async fn list_profile_view(&self) -> Result<ProfileListViewModel> {
        let profiles = self.list_profiles().await?;
        let skill_ids = self
            .app_service
            .list_skills()
            .await
            .context("failed to list skills")?
            .into_iter()
            .map(|asset| asset.asset.id)
            .collect::<HashSet<_>>();
        let mounts = self
            .app_service
            .list_asset_mounts(None)
            .await
            .context("failed to list asset mounts")?;
        let mut mounted_counts = HashMap::<String, usize>::new();
        for mount in mounts {
            if mount.enabled && skill_ids.contains(&mount.asset_id) {
                *mounted_counts.entry(mount.profile_id).or_insert(0) += 1;
            }
        }
        let mut rows = profiles
            .into_iter()
            .map(|profile| ProfileListRow {
                id: profile.id.clone(),
                name: profile.name.clone(),
                app_kind: profile.app_kind.map(app_kind_label).map(str::to_string),
                enabled: profile.enabled,
                deployment_strategy: deployment_strategy_label(profile.deployment_strategy)
                    .to_string(),
                display_target_paths: profile.display_target_paths.clone(),
                mounted_skill_count: mounted_counts.get(&profile.id).copied().unwrap_or(0),
            })
            .collect::<Vec<_>>();
        rows.sort_by(|left, right| left.id.cmp(&right.id));
        Ok(ProfileListViewModel { rows })
    }
}

fn matches_skill_filters(
    item: &CatalogAsset,
    source_filter: &Option<BTreeSet<String>>,
    group_member_filter: &Option<HashSet<String>>,
    origin: Option<SourceOrigin>,
    keyword: Option<&str>,
    sources_by_id: &HashMap<&str, &Source>,
) -> bool {
    if let Some(allowed) = source_filter {
        if !allowed.contains(&item.asset.source_id) {
            return false;
        }
    }
    if let Some(members) = group_member_filter {
        if !members.contains(&item.asset.id) {
            return false;
        }
    }
    if let Some(expected_origin) = origin {
        let matches_origin = sources_by_id
            .get(item.asset.source_id.as_str())
            .map(|source| source.source_origin == expected_origin)
            .unwrap_or(false);
        if !matches_origin {
            return false;
        }
    }
    if let Some(keyword) = keyword {
        let name_match = item.asset.name.to_lowercase().contains(keyword);
        let description_match = item
            .asset
            .description
            .as_deref()
            .map(|description| description.to_lowercase().contains(keyword))
            .unwrap_or(false);
        if !name_match && !description_match {
            return false;
        }
    }
    true
}
