//! Machine-local Skill path remapping repository (#534 / #538 [T05]).

use crate::sql;
use asset_core::contracts::skill_invocation_ports::SkillLocalPathRemappingEntry;
use asset_core::contracts::{AppError, AppResult, StateDomain};
use asset_core::db::{begin_immediate, bump_state_revision_sqlx, StoreError, StoreResult};
use asset_core::host::symlink_path::normalize_remapping_key;
use chrono::Utc;
use sqlx::{Row, SqlitePool};

pub async fn list_skill_local_path_remappings_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<SkillLocalPathRemappingEntry>> {
    let rows = sqlx::query(sql::LIST_SKILL_LOCAL_PATH_REMAPPINGS)
        .fetch_all(pool)
        .await?;
    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        entries.push(SkillLocalPathRemappingEntry {
            raw_path_key: row.try_get("raw_path_key")?,
            target_skill_id: row.try_get("target_skill_id")?,
        });
    }
    Ok(entries)
}

pub async fn save_skill_local_path_remapping_sqlx(
    pool: &SqlitePool,
    raw_path: &str,
    target_skill_id: &str,
) -> AppResult<SkillLocalPathRemappingEntry> {
    let key = normalize_remapping_key(raw_path);
    if key.is_empty() {
        return Err(AppError::Validation(
            "raw_path must not be empty when saving a skill path remapping".to_string(),
        ));
    }
    let target_id = target_skill_id.trim();
    if target_id.is_empty() {
        return Err(AppError::Validation(
            "target_skill_id must not be empty".to_string(),
        ));
    }

    let now = Utc::now().to_rfc3339();
    let mut tx = begin_immediate(pool).await.map_err(AppError::external)?;
    let exists: Option<i64> = sqlx::query_scalar(sql::CHECK_ENABLED_SKILL_EXISTS)
        .bind(target_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|err| AppError::external(StoreError::external(err)))?;
    if exists.is_none() {
        return Err(AppError::NotFound(format!(
            "enabled tracked skill not found: {target_id}"
        )));
    }

    sqlx::query(sql::UPSERT_SKILL_LOCAL_PATH_REMAPPING)
        .bind(&key)
        .bind(target_id)
        .bind(&now)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|err| AppError::external(StoreError::external(err)))?;

    bump_state_revision_sqlx(&mut tx, StateDomain::Skills)
        .await
        .map_err(AppError::external)?;
    tx.commit()
        .await
        .map_err(|err| AppError::external(StoreError::external(err)))?;

    Ok(SkillLocalPathRemappingEntry {
        raw_path_key: key,
        target_skill_id: target_id.to_string(),
    })
}

pub async fn delete_skill_local_path_remapping_sqlx(
    pool: &SqlitePool,
    raw_path: &str,
) -> AppResult<bool> {
    let key = normalize_remapping_key(raw_path);
    if key.is_empty() {
        return Err(AppError::Validation(
            "raw_path must not be empty when deleting a skill path remapping".to_string(),
        ));
    }

    let mut tx = begin_immediate(pool).await.map_err(AppError::external)?;
    let result = sqlx::query(sql::DELETE_SKILL_LOCAL_PATH_REMAPPING)
        .bind(&key)
        .execute(&mut *tx)
        .await
        .map_err(|err| AppError::external(StoreError::external(err)))?;
    let removed = result.rows_affected() > 0;
    if removed {
        bump_state_revision_sqlx(&mut tx, StateDomain::Skills)
            .await
            .map_err(AppError::external)?;
    }
    tx.commit()
        .await
        .map_err(|err| AppError::external(StoreError::external(err)))?;
    Ok(removed)
}
