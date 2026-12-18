use crate::backend::domain::{Asset, AssetFormat, AssetKind};
use crate::backend::store::{StoreError, StoreResult};
use sqlx::{sqlite::SqliteRow, Row as SqlxRow, SqlitePool};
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
    let stored_path: String = row.try_get(4)?;
    let lower = stored_path.to_ascii_lowercase();
    let format = if lower.ends_with(".md") || lower.ends_with(".mdx") {
        AssetFormat::Markdown
    } else {
        AssetFormat::Directory
    };
    Ok(Asset {
        id: row.try_get(0)?,
        source_id: row.try_get(1)?,
        name: row.try_get(2)?,
        kind: AssetKind::Skill,
        format,
        relative_path: row.try_get(3)?,
        stored_path,
        entry_file: row.try_get(5)?,
        description: row.try_get(6)?,
        content_hash: row.try_get(7)?,
        discovered_at: row.try_get(8)?,
        updated_at: row.try_get(9)?,
        detector_id: "legacy.classifier".to_string(),
        detector_version: 1,
    })
}

pub async fn replace_source_assets_sqlx(
    pool: &SqlitePool,
    source_id: &str,
    assets: &[Asset],
) -> StoreResult<()> {
    let mut tx = pool.begin().await?;
    let existing_ids = sqlx::query_scalar::<_, String>(sql::LIST_SKILL_IDS_BY_SOURCE)
        .bind(source_id)
        .fetch_all(&mut *tx)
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
                .execute(&mut *tx)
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
        sqlx::query(sql::UPSERT_SKILL)
            .bind(&asset.id)
            .bind(&asset.source_id)
            .bind(&asset.name)
            .bind(&asset.name)
            .bind(&asset.relative_path)
            .bind(&asset.stored_path)
            .bind(entry_file)
            .bind(&asset.description)
            .bind(&asset.content_hash)
            .bind(&asset.discovered_at)
            .bind(&asset.updated_at)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn update_asset_description_sqlx(pool: &SqlitePool, asset: &Asset) -> StoreResult<()> {
    let result = sqlx::query(sql::UPDATE_ASSET_DESCRIPTION)
        .bind(&asset.description)
        .bind(&asset.updated_at)
        .bind(&asset.id)
        .execute(pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(StoreError::NotFound(format!(
            "asset not found: {}",
            asset.id
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "asset_repo_tests.rs"]
mod tests;
