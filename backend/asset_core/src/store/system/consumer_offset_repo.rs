use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::SqlitePool;

pub async fn is_consumer_offset_initialized_sqlx(
    pool: &SqlitePool,
    consumer_id: &str,
) -> StoreResult<bool> {
    let exists = sqlx::query_scalar::<_, i64>(
        "SELECT EXISTS (SELECT 1 FROM domain_event_consumer_offsets WHERE consumer_id = ?1)",
    )
    .bind(consumer_id)
    .fetch_one(pool)
    .await
    .map(|v| v != 0)
    .map_err(StoreError::Db)?;
    Ok(exists)
}

pub async fn init_consumer_offset_if_missing_sqlx(
    pool: &SqlitePool,
    consumer_id: &str,
    initial_seq: i64,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO domain_event_consumer_offsets (consumer_id, last_seq, updated_at) VALUES (?1, ?2, ?3)",
    )
    .bind(consumer_id)
    .bind(initial_seq)
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(StoreError::Db)?;
    Ok(())
}

pub async fn load_consumer_last_seq_sqlx(
    pool: &SqlitePool,
    consumer_id: &str,
) -> StoreResult<Option<i64>> {
    sqlx::query_scalar::<_, i64>(
        "SELECT last_seq FROM domain_event_consumer_offsets WHERE consumer_id = ?1",
    )
    .bind(consumer_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::Db)
}

pub async fn upsert_consumer_offset_sqlx(
    pool: &SqlitePool,
    consumer_id: &str,
    last_seq: i64,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO domain_event_consumer_offsets (consumer_id, last_seq, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT (consumer_id) DO UPDATE SET last_seq = excluded.last_seq, updated_at = excluded.updated_at",
    )
    .bind(consumer_id)
    .bind(last_seq)
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(StoreError::Db)?;
    Ok(())
}


pub async fn upsert_consumer_offset_max_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    consumer_id: &str,
    last_seq: i64,
    updated_at: &str,
) -> StoreResult<()> {
    sqlx::query(
        "INSERT INTO domain_event_consumer_offsets (consumer_id, last_seq, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT (consumer_id) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq), updated_at = excluded.updated_at",
    )
    .bind(consumer_id)
    .bind(last_seq)
    .bind(updated_at)
    .execute(&mut *conn)
    .await
    .map_err(StoreError::Db)?;
    Ok(())
}

pub async fn load_all_tenant_ids_sqlx(pool: &SqlitePool) -> StoreResult<Vec<String>> {
    sqlx::query_scalar::<_, String>("SELECT id FROM tenants ORDER BY id")
        .fetch_all(pool)
        .await
        .map_err(StoreError::Db)
}

#[cfg(test)]
#[path = "consumer_offset_repo_tests.rs"]
mod tests;
