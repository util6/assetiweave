//! 底座模型标签词典存储与事务级级联删除。
//!
//! 词典复用 `model_pricing_metadata`（`key = 'model_tags_v1'`），
//! 标签绑定稀疏保存在 `local_model_pricing.tag_ids_json`。

use crate::pricing::model_tags::{
    encode_model_tags_json, encode_tag_ids_json, parse_model_tags_json, parse_tag_ids_json,
    ModelTagDefinitionDto,
};
use crate::pricing::pricing_repo::get_pricing_metadata_sqlx;
use asset_core::db::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

pub const MODEL_TAGS_METADATA_KEY: &str = "model_tags_v1";

pub async fn load_model_tags_sqlx(pool: &SqlitePool) -> StoreResult<Vec<ModelTagDefinitionDto>> {
    let raw = get_pricing_metadata_sqlx(pool, MODEL_TAGS_METADATA_KEY).await?;
    Ok(parse_model_tags_json(raw.as_deref()))
}

pub async fn save_model_tags_sqlx(
    pool: &SqlitePool,
    tags: &[ModelTagDefinitionDto],
) -> StoreResult<()> {
    let encoded = encode_model_tags_json(tags);
    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    sqlx::query(
        r#"
        INSERT INTO model_pricing_metadata (key, value, updated_at)
        VALUES (?, ?, ?)
        ON CONFLICT(key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(MODEL_TAGS_METADATA_KEY)
    .bind(&encoded)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    asset_core::db::bump_state_revision_sqlx(
        &mut tx,
        asset_core::contracts::StateDomain::Conversations,
    )
    .await
    .map_err(StoreError::external)?;
    tx.commit().await?;
    Ok(())
}

/// 在单个 SQLite 事务内删除词典标签并清理所有 `local_model_pricing.tag_ids_json` 悬空引用。
pub async fn delete_model_tag_sqlx(
    pool: &SqlitePool,
    tag_id: &str,
) -> StoreResult<Vec<ModelTagDefinitionDto>> {
    let clean_tag_id = tag_id.trim();
    if clean_tag_id.is_empty() {
        return Err(StoreError::Validation("tag_id cannot be empty".to_string()));
    }

    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let existing_raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM model_pricing_metadata WHERE key = ?")
            .bind(MODEL_TAGS_METADATA_KEY)
            .fetch_optional(&mut *tx)
            .await?;

    let mut tags = parse_model_tags_json(existing_raw.as_deref());
    let Some(pos) = tags.iter().position(|tag| tag.id == clean_tag_id) else {
        return Err(StoreError::NotFound(format!(
            "model tag not found: {clean_tag_id}"
        )));
    };
    tags.remove(pos);

    let now = Utc::now().to_rfc3339();
    let encoded_catalog = encode_model_tags_json(&tags);
    sqlx::query(
        r#"
        INSERT INTO model_pricing_metadata (key, value, updated_at)
        VALUES (?, ?, ?)
        ON CONFLICT(key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(MODEL_TAGS_METADATA_KEY)
    .bind(&encoded_catalog)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let tagged_rows = sqlx::query(
        "SELECT base_model_id, tag_ids_json FROM local_model_pricing \
         WHERE tag_ids_json IS NOT NULL",
    )
    .fetch_all(&mut *tx)
    .await?;

    for row in tagged_rows {
        let base_model_id: String = row.get("base_model_id");
        let raw_json: Option<String> = row.get("tag_ids_json");
        let mut ids = parse_tag_ids_json(raw_json.as_deref());
        let prev_len = ids.len();
        ids.retain(|id| id != clean_tag_id);
        if ids.len() == prev_len {
            continue;
        }
        let next_json = encode_tag_ids_json(&ids);
        sqlx::query(
            "UPDATE local_model_pricing SET tag_ids_json = ?, updated_at = ? \
             WHERE base_model_id = ?",
        )
        .bind(next_json)
        .bind(&now)
        .bind(&base_model_id)
        .execute(&mut *tx)
        .await?;
    }

    asset_core::db::bump_state_revision_sqlx(
        &mut tx,
        asset_core::contracts::StateDomain::Conversations,
    )
    .await
    .map_err(StoreError::external)?;
    tx.commit().await?;
    Ok(tags)
}

#[cfg(test)]
#[path = "model_tag_repo_tests.rs"]
mod tests;
