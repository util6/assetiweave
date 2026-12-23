use crate::db::StoreError;
use crate::db::StoreResult;
use chrono::Utc;
use sqlx::{Row, Sqlite, SqlitePool, Transaction};

pub use crate::events::OutboxEnvelope;
pub use crate::events::OutboxRecord;

pub async fn append_outbox_event_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    envelope: &OutboxEnvelope,
) -> StoreResult<()> {
    let _ = append_outbox_event_returning_seq_sqlx_tx(tx, envelope).await?;
    Ok(())
}

pub async fn append_outbox_event_returning_seq_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    envelope: &OutboxEnvelope,
) -> StoreResult<i64> {
    let seq = sqlx::query_scalar::<_, i64>(
        r#"
        INSERT INTO domain_event_outbox (
            event_id, event_type, source_id,
            revision_start, revision_end, payload, created_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
        RETURNING seq
        "#,
    )
    .bind(&envelope.event_id)
    .bind(&envelope.event_type)
    .bind(&envelope.source_id)
    .bind(envelope.revision_start)
    .bind(envelope.revision_end)
    .bind(&envelope.payload)
    .bind(Utc::now().to_rfc3339())
    .fetch_one(&mut **tx)
    .await
    .map_err(StoreError::Db)?;
    Ok(seq)
}

pub async fn load_max_outbox_seq_sqlx(pool: &SqlitePool) -> StoreResult<i64> {
    let val = sqlx::query_scalar::<_, Option<i64>>("SELECT MAX(seq) FROM domain_event_outbox")
        .fetch_one(pool)
        .await
        .map_err(StoreError::Db)?;
    Ok(val.unwrap_or(0))
}

pub async fn load_pending_outbox_records_sqlx(
    pool: &SqlitePool,
    consumer_id: &str,
    limit: i64,
) -> StoreResult<Vec<OutboxRecord>> {
    let rows = sqlx::query(
        "SELECT seq, event_id, event_type, source_id, revision_start, revision_end, payload \
         FROM domain_event_outbox \
         WHERE seq > COALESCE((SELECT last_seq FROM domain_event_consumer_offsets WHERE consumer_id = ?1), 0) \
         ORDER BY seq ASC LIMIT ?2",
    )
    .bind(consumer_id)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(StoreError::Db)?;

    rows.into_iter()
        .map(|row| {
            Ok(OutboxRecord {
                seq: row
                    .try_get(0)
                    .map_err(|e| StoreError::External(e.to_string()))?,
                event_id: row
                    .try_get(1)
                    .map_err(|e| StoreError::External(e.to_string()))?,
                event_type: row
                    .try_get(2)
                    .map_err(|e| StoreError::External(e.to_string()))?,
                source_id: row
                    .try_get(3)
                    .map_err(|e| StoreError::External(e.to_string()))?,
                revision_start: row
                    .try_get(4)
                    .map_err(|e| StoreError::External(e.to_string()))?,
                revision_end: row
                    .try_get(5)
                    .map_err(|e| StoreError::External(e.to_string()))?,
                payload: row
                    .try_get(6)
                    .map_err(|e| StoreError::External(e.to_string()))?,
            })
        })
        .collect()
}

pub async fn count_pending_outbox_events_sqlx(
    pool: &SqlitePool,
    consumer_id: &str,
) -> StoreResult<i64> {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM domain_event_outbox AS events WHERE EXISTS (SELECT 1 FROM domain_event_consumer_offsets AS offsets WHERE offsets.consumer_id = ?1 AND offsets.last_seq < events.seq)",
    )
    .bind(consumer_id)
    .fetch_one(pool)
    .await
    .map_err(StoreError::Db)
}

pub async fn prune_retained_outbox_events_sqlx(
    pool: &SqlitePool,
    safe_seq: i64,
) -> StoreResult<u64> {
    let removed = sqlx::query(
        "DELETE FROM domain_event_outbox WHERE seq < ?1 AND created_at < datetime('now', '-30 days')",
    )
    .bind(safe_seq)
    .execute(pool)
    .await
    .map_err(StoreError::Db)?;
    Ok(removed.rows_affected())
}

#[cfg(test)]
#[path = "outbox_repo_tests.rs"]
mod tests;
