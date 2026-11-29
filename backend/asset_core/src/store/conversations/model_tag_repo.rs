//! 底座模型标签词典存储与事务级级联删除。
//!
//! 词典复用 `model_pricing_metadata`（`key = 'model_tags_v1'`），
//! 标签绑定稀疏保存在 `local_model_pricing.tag_ids_json`。

use crate::backend::domain::conversations::model_tags::{
    encode_model_tags_json, encode_tag_ids_json, parse_model_tags_json, parse_tag_ids_json,
    ModelTagDefinitionDto,
};
use crate::backend::store::conversations::pricing_repo::{
    get_pricing_metadata_sqlx, set_pricing_metadata_sqlx,
};
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{Row as _, SqlitePool};

pub const MODEL_TAGS_METADATA_KEY: &str = "model_tags_v1";

pub async fn load_model_tags_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<ModelTagDefinitionDto>> {
    let raw = get_pricing_metadata_sqlx(pool, tenant_id, MODEL_TAGS_METADATA_KEY).await?;
    Ok(parse_model_tags_json(raw.as_deref()))
}

pub async fn save_model_tags_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    tags: &[ModelTagDefinitionDto],
) -> StoreResult<()> {
    let encoded = encode_model_tags_json(tags);
    set_pricing_metadata_sqlx(pool, tenant_id, MODEL_TAGS_METADATA_KEY, &encoded).await
}

/// 在单个 SQLite 事务内删除词典标签并清理所有 `local_model_pricing.tag_ids_json` 悬空引用。
pub async fn delete_model_tag_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    tag_id: &str,
) -> StoreResult<Vec<ModelTagDefinitionDto>> {
    let clean_tag_id = tag_id.trim();
    if clean_tag_id.is_empty() {
        return Err(StoreError::Validation("tag_id cannot be empty".to_string()));
    }

    let mut tx = pool.begin().await?;
    let existing_raw: Option<String> = sqlx::query_scalar(
        "SELECT value FROM model_pricing_metadata WHERE tenant_id = ? AND key = ?",
    )
    .bind(tenant_id)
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
        INSERT INTO model_pricing_metadata (tenant_id, key, value, updated_at)
        VALUES (?, ?, ?, ?)
        ON CONFLICT(tenant_id, key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at
        "#,
    )
    .bind(tenant_id)
    .bind(MODEL_TAGS_METADATA_KEY)
    .bind(&encoded_catalog)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    let tagged_rows = sqlx::query(
        "SELECT base_model_id, tag_ids_json FROM local_model_pricing \
         WHERE tenant_id = ? AND tag_ids_json IS NOT NULL",
    )
    .bind(tenant_id)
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
             WHERE tenant_id = ? AND base_model_id = ?",
        )
        .bind(next_json)
        .bind(&now)
        .bind(tenant_id)
        .bind(&base_model_id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;
    Ok(tags)
}

#[cfg(test)]
#[path = "model_tag_repo_tests.rs"]
mod tests;
