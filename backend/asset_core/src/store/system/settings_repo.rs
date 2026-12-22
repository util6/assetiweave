use crate::backend::store::{StoreError, StoreResult};
use serde_json::Value;
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};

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
    save_app_settings_inner(pool, false, schema_version, settings).await
}

/// Settings save that also bumps the `settings` state revision (#345 / ADR-0027).
///
/// The caller at the business boundary (`AppService::save_app_settings`)
/// triggers the cross-process doorbell revision bump in the same transaction.
pub async fn save_app_settings_with_revision_sqlx(
    pool: &SqlitePool,
    schema_version: u32,
    settings: &Value,
) -> StoreResult<()> {
    save_app_settings_inner(pool, true, schema_version, settings).await
}

async fn save_app_settings_inner(
    pool: &SqlitePool,
    bump_revision: bool,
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
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    query.build().execute(&mut *tx).await?;
    if bump_revision {
        crate::backend::store::bump_state_revision_sqlx(
            &mut tx,
            crate::backend::domain::StateDomain::Settings,
        )
        .await
        .map_err(StoreError::external)?;
    }
    tx.commit().await.map_err(StoreError::external)
}

pub async fn upsert_setting_marker_sqlx(
    pool: &SqlitePool,
    key: &str,
    value: &str,
) -> StoreResult<()> {
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    upsert_setting_marker_sqlx_tx(&mut tx, key, value).await?;
    tx.commit().await.map_err(StoreError::external)
}

pub async fn upsert_setting_marker_sqlx_tx(
    conn: &mut SqliteConnection,
    key: &str,
    value: &str,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) \
         VALUES (?1, 1, ?2, ?3) \
         ON CONFLICT(settings_id) DO UPDATE SET \
            schema_version = excluded.schema_version, \
            settings_json = excluded.settings_json, \
            updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(value)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&mut *conn)
    .await?;
    Ok(())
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
