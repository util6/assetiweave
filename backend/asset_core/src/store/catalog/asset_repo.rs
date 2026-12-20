use crate::backend::domain::{
    normalize_skill_slug, Asset, AssetFormat, AssetKind, SkillInvocationMode, SkillMetadata,
    StateDomain,
};
use crate::backend::store::{bump_state_revision_sqlx, StoreError, StoreResult};
use sqlx::{sqlite::SqliteRow, Row as SqlxRow, Sqlite, SqlitePool, Transaction};
use std::collections::HashSet;

use super::sql;

pub async fn load_assets_sqlx(
    pool: &SqlitePool,
    kind: Option<AssetKind>,
) -> StoreResult<Vec<Asset>> {
    if let Some(kind) = kind {
        if kind != AssetKind::Skill {
            return Ok(Vec::new());
        }
    }
    let rows = sqlx::query(sql::LIST_ASSETS).fetch_all(pool).await?;
    rows.iter().map(map_sqlx_asset_row).collect()
}

pub async fn load_asset_sqlx(pool: &SqlitePool, asset_id: &str) -> StoreResult<Option<Asset>> {
    sqlx::query(sql::LOAD_ASSET)
        .bind(asset_id)
        .fetch_optional(pool)
        .await?
        .as_ref()
        .map(map_sqlx_asset_row)
        .transpose()
}

fn map_sqlx_asset_row(row: &SqliteRow) -> StoreResult<Asset> {
    let raw_slug: String = row.try_get(2)?;
    let name: String = row.try_get(3)?;
    let stored_path: String = row.try_get(5)?;
    let invocation_raw: String = row.try_get(8)?;
    let metadata_raw: String = row.try_get(10)?;
    let lower = stored_path.to_ascii_lowercase();
    let format = if lower.ends_with(".md") || lower.ends_with(".mdx") {
        AssetFormat::Markdown
    } else {
        AssetFormat::Directory
    };
    let slug = if raw_slug.trim().is_empty() {
        normalize_skill_slug(&name)
    } else {
        raw_slug
    };
    let metadata = serde_json::from_str::<SkillMetadata>(&metadata_raw).unwrap_or_default();
    Ok(Asset {
        id: row.try_get(0)?,
        source_id: row.try_get(1)?,
        slug,
        name,
        kind: AssetKind::Skill,
        format,
        relative_path: row.try_get(4)?,
        stored_path,
        entry_file: row.try_get(6)?,
        description: row.try_get(7)?,
        invocation_mode: SkillInvocationMode::from_db_str(&invocation_raw),
        content_hash: row.try_get(9)?,
        metadata,
        discovered_at: row.try_get(11)?,
        updated_at: row.try_get(12)?,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
    })
}

pub async fn replace_source_assets_sqlx(
    pool: &SqlitePool,
    source_id: &str,
    assets: &[Asset],
) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    replace_source_assets_tx(&mut tx, source_id, assets).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Skills).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn replace_source_assets_tx(
    tx: &mut Transaction<'_, Sqlite>,
    source_id: &str,
    assets: &[Asset],
) -> StoreResult<()> {
    let existing_ids = sqlx::query_scalar::<_, String>(sql::LIST_SKILL_IDS_BY_SOURCE)
        .bind(source_id)
        .fetch_all(&mut **tx)
        .await?;

    let skill_assets = assets
        .iter()
        .filter(|asset| asset.kind == AssetKind::Skill)
        .collect::<Vec<_>>();

    let retained_ids = skill_assets
        .iter()
        .map(|asset| asset.id.as_str())
        .collect::<HashSet<_>>();

    // Delete only disappeared skills so FK `ON DELETE CASCADE` never wipes
    // `skill_mounts`, `skill_group_members`, or `skill_upstreams` of retained skills.
    for existing_id in existing_ids {
        if !retained_ids.contains(existing_id.as_str()) {
            sqlx::query(sql::DELETE_SKILL_BY_ID)
                .bind(&existing_id)
                .execute(&mut **tx)
                .await?;
        }
    }

    for asset in skill_assets {
        let entry_file = asset
            .entry_file
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("SKILL.md");
        let slug = asset.effective_slug();
        let metadata_json =
            serde_json::to_string(&asset.metadata).unwrap_or_else(|_| "{}".to_string());
        sqlx::query(sql::UPSERT_SKILL)
            .bind(&asset.id)
            .bind(&asset.source_id)
            .bind(slug)
            .bind(&asset.name)
            .bind(&asset.relative_path)
            .bind(&asset.stored_path)
            .bind(entry_file)
            .bind(&asset.description)
            .bind(asset.invocation_mode.as_str())
            .bind(&asset.content_hash)
            .bind(&metadata_json)
            .bind(&asset.discovered_at)
            .bind(&asset.updated_at)
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

pub async fn update_asset_description_sqlx(pool: &SqlitePool, asset: &Asset) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let result = sqlx::query(sql::UPDATE_ASSET_DESCRIPTION)
        .bind(&asset.description)
        .bind(&asset.updated_at)
        .bind(&asset.id)
        .execute(&mut *tx)
        .await?;
    if result.rows_affected() == 0 {
        return Err(StoreError::NotFound(format!(
            "asset not found: {}",
            asset.id
        )));
    }
    bump_state_revision_sqlx(&mut tx, StateDomain::Skills).await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[path = "asset_repo_tests.rs"]
mod tests;
