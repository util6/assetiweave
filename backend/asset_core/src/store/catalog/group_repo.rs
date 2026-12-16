use crate::backend::domain::{
    Asset, AssetGroup, AssetGroupDetail, AssetGroupMemberOrigin, AssetGroupResolvedMember,
    AssetGroupRules, AssetKind,
};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use globset::{Glob, GlobSet, GlobSetBuilder};
use sqlx::{sqlite::SqliteRow, Row as SqlxRow, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

use super::{
    codec::{decode_enum_app, decode_json_app, encode_enum_app, encode_json_app},
    sql,
};

pub async fn load_skill_group_details_sqlx(
    pool: &SqlitePool,
    assets: &[Asset],
) -> StoreResult<Vec<AssetGroupDetail>> {
    let groups = load_asset_groups_by_kind_sqlx(pool, AssetKind::Skill).await?;
    let manual_members = load_group_members_sqlx(pool).await?;
    groups
        .into_iter()
        .map(|group| build_group_detail(group, assets, &manual_members))
        .collect()
}

pub async fn load_skill_group_details_by_ids_sqlx(
    pool: &SqlitePool,
    group_ids: &BTreeSet<String>,
    assets: &[Asset],
) -> StoreResult<Vec<AssetGroupDetail>> {
    let groups = load_asset_groups_by_kind_sqlx(pool, AssetKind::Skill)
        .await?
        .into_iter()
        .filter(|group| group_ids.contains(&group.id))
        .collect::<Vec<_>>();
    let manual_members = load_group_members_sqlx(pool).await?;
    groups
        .into_iter()
        .map(|group| build_group_detail(group, assets, &manual_members))
        .collect()
}

pub async fn load_skill_group_detail_sqlx(
    pool: &SqlitePool,
    group_id: &str,
    assets: &[Asset],
) -> StoreResult<AssetGroupDetail> {
    let group = load_asset_group_sqlx(pool, group_id)
        .await?
        .ok_or_else(|| StoreError::NotFound(format!("asset group not found: {group_id}")))?;
    if group.asset_kind != AssetKind::Skill {
        return Err(StoreError::Validation(
            "only skill groups are supported".to_string(),
        ));
    }
    let manual_members = load_group_members_sqlx(pool).await?;
    build_group_detail(group, assets, &manual_members)
}

pub async fn upsert_asset_group_sqlx(pool: &SqlitePool, group: &AssetGroup) -> StoreResult<()> {
    let mut tx = pool.begin().await?;
    upsert_asset_group_tx(&mut tx, group).await?;
    bump_asset_sources_revision_tx(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

/// Create (or upsert) an asset group together with its manual skill members
/// in a single SQLite transaction and a single `asset_sources` revision bump.
/// Any invalid member rolls the whole write back without moving the revision.
pub async fn create_asset_group_with_members_sqlx(
    pool: &SqlitePool,
    group: &AssetGroup,
    asset_ids: &[String],
    assets: &[Asset],
) -> StoreResult<()> {
    let member_asset_ids = validate_member_asset_ids(asset_ids, assets)?;
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin().await?;
    upsert_asset_group_tx(&mut tx, group).await?;
    replace_group_members_tx(&mut tx, &group.id, &member_asset_ids, &now).await?;
    bump_asset_sources_revision_tx(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn upsert_asset_group_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    group: &AssetGroup,
) -> StoreResult<()> {
    validate_asset_group(group)?;
    let icon_svg = group.icon_svg.as_ref().map(encode_json_app).transpose()?;
    sqlx::query(sql::UPSERT_ASSET_GROUP)
        .bind(&group.id)
        .bind(group.name.trim())
        .bind(
            group
                .description
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty()),
        )
        .bind(group.color.trim())
        .bind(encode_enum_app(group.asset_kind)?)
        .bind(
            group
                .display_icon
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty()),
        )
        .bind(icon_svg)
        .bind(if group.enabled { 1 } else { 0 })
        .bind(group.sort_order)
        .bind(encode_json_app(&normalize_rules(&group.rules))?)
        .bind(&group.created_at)
        .bind(&group.updated_at)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn bump_asset_sources_revision_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
) -> StoreResult<()> {
    // ADR-0025: asset-group writes are `asset_sources` writes; bump once in the
    // same transaction so a rolled-back write never moves the revision.
    crate::backend::store::bump_state_revision_sqlx(
        tx,
        crate::backend::domain::StateDomain::AssetSources,
    )
    .await?;
    Ok(())
}

fn validate_member_asset_ids<'a>(
    asset_ids: &'a [String],
    assets: &[Asset],
) -> StoreResult<BTreeSet<&'a str>> {
    let skill_asset_ids = assets
        .iter()
        .filter(|asset| asset.kind == AssetKind::Skill)
        .map(|asset| asset.id.as_str())
        .collect::<BTreeSet<_>>();
    let deduped = asset_ids
        .iter()
        .map(|asset_id| asset_id.trim())
        .filter(|asset_id| !asset_id.is_empty())
        .collect::<BTreeSet<_>>();
    if let Some(missing_or_invalid) = deduped
        .iter()
        .find(|asset_id| !skill_asset_ids.contains(**asset_id))
    {
        return Err(StoreError::Validation(format!(
            "asset is not a scanned skill: {missing_or_invalid}"
        )));
    }
    Ok(deduped)
}

async fn replace_group_members_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    group_id: &str,
    asset_ids: &BTreeSet<&str>,
    now: &str,
) -> StoreResult<()> {
    sqlx::query(sql::DELETE_ASSET_GROUP_MEMBERS)
        .bind(group_id)
        .execute(&mut **tx)
        .await?;
    for asset_id in asset_ids {
        sqlx::query(sql::INSERT_ASSET_GROUP_MEMBER)
            .bind(group_id)
            .bind(*asset_id)
            .bind(now)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

pub async fn delete_asset_group_sqlx(pool: &SqlitePool, group_id: &str) -> StoreResult<()> {
    let mut tx = pool.begin().await?;
    sqlx::query(sql::DELETE_ASSET_GROUP_MEMBERS)
        .bind(group_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(sql::DELETE_ASSET_GROUP)
        .bind(group_id)
        .execute(&mut *tx)
        .await?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::AssetSources,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub async fn replace_asset_group_members_sqlx(
    pool: &SqlitePool,
    group_id: &str,
    asset_ids: &[String],
    assets: &[Asset],
) -> StoreResult<()> {
    let group = load_asset_group_sqlx(pool, group_id)
        .await?
        .ok_or_else(|| StoreError::NotFound(format!("asset group not found: {group_id}")))?;
    if group.asset_kind != AssetKind::Skill {
        return Err(StoreError::Validation(
            "only skill groups are supported".to_string(),
        ));
    }

    let deduped = validate_member_asset_ids(asset_ids, assets)?;
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin().await?;
    replace_group_members_tx(&mut tx, group_id, &deduped, &now).await?;
    bump_asset_sources_revision_tx(&mut tx).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn delete_orphan_asset_group_members_sqlx(pool: &SqlitePool) -> StoreResult<()> {
    sqlx::query(sql::DELETE_ORPHAN_ASSET_GROUP_MEMBERS)
        .execute(pool)
        .await?;
    Ok(())
}

pub fn validate_asset_group(group: &AssetGroup) -> StoreResult<()> {
    if group.name.trim().is_empty() {
        return Err(StoreError::Validation(
            "asset group name is required".to_string(),
        ));
    }
    if group.asset_kind != AssetKind::Skill {
        return Err(StoreError::Validation(
            "only skill groups are supported".to_string(),
        ));
    }
    if group.color.trim().is_empty() {
        return Err(StoreError::Validation(
            "asset group color is required".to_string(),
        ));
    }
    build_glob_set(&group.rules.relative_path_globs).map(|_| ())
}

pub fn normalize_rules(rules: &AssetGroupRules) -> AssetGroupRules {
    AssetGroupRules {
        source_ids: normalize_string_list(&rules.source_ids),
        relative_path_globs: normalize_string_list(&rules.relative_path_globs),
        name_contains: rules
            .name_contains
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
    }
}

pub fn build_group_detail(
    group: AssetGroup,
    assets: &[Asset],
    manual_members: &BTreeMap<String, BTreeSet<String>>,
) -> StoreResult<AssetGroupDetail> {
    let manual_asset_ids = manual_members
        .get(&group.id)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .collect::<Vec<_>>();
    let rule_asset_ids = resolve_rule_asset_ids(&group.rules, assets)?;
    let mut origins = BTreeMap::new();

    for asset_id in &manual_asset_ids {
        origins.insert(asset_id.clone(), AssetGroupMemberOrigin::Manual);
    }
    for asset_id in rule_asset_ids {
        origins
            .entry(asset_id)
            .and_modify(|origin| *origin = AssetGroupMemberOrigin::ManualAndRule)
            .or_insert(AssetGroupMemberOrigin::Rule);
    }

    Ok(AssetGroupDetail {
        group,
        members: origins
            .into_iter()
            .map(|(asset_id, origin)| AssetGroupResolvedMember { asset_id, origin })
            .collect(),
        manual_asset_ids,
    })
}

async fn load_asset_groups_by_kind_sqlx(
    pool: &SqlitePool,
    kind: AssetKind,
) -> StoreResult<Vec<AssetGroup>> {
    let rows = sqlx::query(sql::LIST_ASSET_GROUPS_BY_KIND)
        .bind(encode_enum_app(kind)?)
        .fetch_all(pool)
        .await?;
    rows.iter().map(map_sqlx_asset_group_row).collect()
}

async fn load_asset_group_sqlx(
    pool: &SqlitePool,
    group_id: &str,
) -> StoreResult<Option<AssetGroup>> {
    let row = sqlx::query(sql::GET_ASSET_GROUP)
        .bind(group_id)
        .fetch_optional(pool)
        .await?;
    row.as_ref().map(map_sqlx_asset_group_row).transpose()
}

async fn load_group_members_sqlx(
    pool: &SqlitePool,
) -> StoreResult<BTreeMap<String, BTreeSet<String>>> {
    let rows = sqlx::query(sql::LIST_ASSET_GROUP_MEMBERS)
        .fetch_all(pool)
        .await?;
    let mut grouped = BTreeMap::new();
    for row in rows {
        let group_id = row.try_get::<String, _>(0)?;
        let asset_id = row.try_get::<String, _>(1)?;
        grouped
            .entry(group_id)
            .or_insert_with(BTreeSet::new)
            .insert(asset_id);
    }
    Ok(grouped)
}

fn map_sqlx_asset_group_row(row: &SqliteRow) -> StoreResult<AssetGroup> {
    let rules_payload: String = row.try_get(9)?;
    Ok(AssetGroup {
        id: row.try_get(0)?,
        name: row.try_get(1)?,
        description: row.try_get(2)?,
        color: row.try_get(3)?,
        asset_kind: decode_enum_app(row.try_get::<String, _>(4)?)?,
        display_icon: row.try_get(5)?,
        icon_svg: row
            .try_get::<Option<String>, _>(6)?
            .map(decode_json_app)
            .transpose()?,
        enabled: row.try_get::<i64, _>(7)? == 1,
        sort_order: row.try_get(8)?,
        rules: decode_json_app(rules_payload)?,
        created_at: row.try_get(10)?,
        updated_at: row.try_get(11)?,
    })
}

fn resolve_rule_asset_ids(rules: &AssetGroupRules, assets: &[Asset]) -> StoreResult<Vec<String>> {
    let rules = normalize_rules(rules);
    if rules.source_ids.is_empty()
        && rules.relative_path_globs.is_empty()
        && rules.name_contains.is_none()
    {
        return Ok(Vec::new());
    }

    let source_ids = rules.source_ids.into_iter().collect::<BTreeSet<_>>();
    let glob_set = build_glob_set(&rules.relative_path_globs)?;
    let name_contains = rules.name_contains.map(|value| value.to_lowercase());

    Ok(assets
        .iter()
        .filter(|asset| asset.kind == AssetKind::Skill)
        .filter(|asset| source_ids.is_empty() || source_ids.contains(&asset.source_id))
        .filter(|asset| {
            glob_set
                .as_ref()
                .map(|set| set.is_match(&asset.relative_path))
                .unwrap_or(true)
        })
        .filter(|asset| {
            name_contains
                .as_ref()
                .map(|needle| asset.name.to_lowercase().contains(needle))
                .unwrap_or(true)
        })
        .map(|asset| asset.id.clone())
        .collect())
}

fn build_glob_set(patterns: &[String]) -> StoreResult<Option<GlobSet>> {
    let patterns = normalize_string_list(patterns);
    if patterns.is_empty() {
        return Ok(None);
    }

    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder
            .add(Glob::new(&pattern).map_err(|error| StoreError::Validation(error.to_string()))?);
    }
    builder
        .build()
        .map(Some)
        .map_err(|error| StoreError::Validation(error.to_string()))
}

fn normalize_string_list(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
#[path = "group_repo_tests.rs"]
mod tests;
