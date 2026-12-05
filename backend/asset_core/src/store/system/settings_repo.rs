use crate::backend::store::{StoreError, StoreResult};
use serde_json::Value;
use sqlx::{QueryBuilder, Sqlite, SqlitePool};

pub const APP_SETTINGS_ID: &str = "global";

pub async fn load_app_settings_sqlx(pool: &SqlitePool) -> StoreResult<Option<(u32, Value)>> {
    let row = sqlx::query_as::<_, (i64, String)>(
        "SELECT schema_version, settings_json
         FROM app_settings
         WHERE settings_id = ?1",
    )
    .bind(APP_SETTINGS_ID)
    .fetch_optional(pool)
    .await?;
    row.map(|(schema_version, settings_json)| {
        let schema_version = u32::try_from(schema_version).map_err(|_| {
            StoreError::Storage("settings schema version is out of range".to_string())
        })?;
        let settings = crate::backend::store::codec::decode_json(&settings_json)?;
        Ok((schema_version, settings))
    })
    .transpose()
}

pub async fn save_app_settings_sqlx(
    pool: &SqlitePool,
    schema_version: u32,
    settings: &Value,
) -> StoreResult<()> {
    save_app_settings_inner(pool, None, schema_version, settings).await
}

/// Settings save that also bumps the tenant's `settings` revision (#345).
///
/// Settings are stored globally, but the revision is per tenant: the caller
/// that owns the tenant context (AppService) decides whose doorbell rings.
pub async fn save_app_settings_for_tenant_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    schema_version: u32,
    settings: &Value,
) -> StoreResult<()> {
    save_app_settings_inner(pool, Some(tenant_id), schema_version, settings).await
}

async fn save_app_settings_inner(
    pool: &SqlitePool,
    tenant_id: Option<&str>,
    schema_version: u32,
    settings: &Value,
) -> StoreResult<()> {
    let settings_json = crate::backend::store::codec::encode_json(settings)?;
    let mut query = QueryBuilder::<Sqlite>::new(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) ",
    );
    query.push("VALUES (");
    query.push_bind(APP_SETTINGS_ID);
    query.push(", ");
    query.push_bind(i64::from(schema_version));
    query.push(", ");
    query.push_bind(settings_json);
    query.push(", datetime('now')) ");
    query.push(
        "ON CONFLICT(settings_id) DO UPDATE SET
            schema_version = excluded.schema_version,
            settings_json = CASE
                WHEN json_extract(app_settings.settings_json, '$.locale') IS NOT NULL
                     AND json_extract(excluded.settings_json, '$.locale') IS NULL
                THEN json_set(excluded.settings_json, '$.locale', json_extract(app_settings.settings_json, '$.locale'))
                ELSE excluded.settings_json
            END,
            updated_at = excluded.updated_at",
    );
    let mut tx = pool.begin().await.map_err(StoreError::external)?;
    query.build().execute(&mut *tx).await?;
    if let Some(tenant_id) = tenant_id {
        crate::backend::store::bump_state_revision_sqlx(
            &mut tx,
            tenant_id,
            crate::backend::domain::StateDomain::Settings,
        )
        .await
        .map_err(StoreError::external)?;
    }
    tx.commit().await.map_err(StoreError::external)
}

pub async fn initialize_app_locale_sqlx(pool: &SqlitePool, locale: &str) -> StoreResult<Value> {
    sqlx::query(
        "UPDATE app_settings
         SET settings_json = json_set(settings_json, '$.locale', ?1),
             updated_at = datetime('now')
         WHERE settings_id = ?2
           AND json_extract(settings_json, '$.locale') IS NULL",
    )
    .bind(locale)
    .bind(APP_SETTINGS_ID)
    .execute(pool)
    .await?;

    let (_, stored) = load_app_settings_sqlx(pool)
        .await?
        .ok_or_else(|| StoreError::Storage("settings not found".to_string()))?;
    Ok(stored)
}

#[cfg(test)]
#[path = "settings_repo_tests.rs"]
mod tests;
