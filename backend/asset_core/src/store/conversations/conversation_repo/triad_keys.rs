//! Purely derived transitional lookup table `conversation_triad_part_keys` (#488).
//!
//! Maps `(record_kind, id_key)` to `(session_id, turn_id, part_index, is_response)`
//! so short-ID prefix lookups, single-card reads, and triad translation updates
//! never scan or deserialize `conversation_turns.process` / `response` across the DB.

use sqlx::{AssertSqlSafe, Row, Sqlite, SqlitePool, Transaction};

use crate::backend::domain::conversations::triad::TurnProcess;
use crate::backend::domain::conversations::{
    derive_conversation_part_id, derive_part_id_key, derive_standard_part_id,
    ConversationRecordKind,
};
use crate::backend::store::database::{begin_immediate, table_exists};
use crate::backend::store::{StoreError, StoreResult};

const BACKFILL_MARKER_ID: &str = "conversation.triad_part_keys_backfill_v1";
const BACKFILL_VERSION: i64 = 1;
const BACKFILL_BATCH_SIZE: i64 = 400;
const INSERT_CHUNK_SIZE: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriadPartKeyRow {
    pub record_kind: &'static str,
    pub id_key: [u8; 8],
    pub session_id: String,
    pub turn_id: String,
    pub part_index: i64,
    pub is_response: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriadPartKeyMatch {
    pub record_kind: &'static str,
    pub id_key: [u8; 8],
    pub session_id: String,
    pub turn_id: String,
    pub part_index: i64,
    pub is_response: bool,
}

pub(crate) fn record_kind_key(kind: ConversationRecordKind) -> &'static str {
    match kind {
        ConversationRecordKind::Session => "session",
        ConversationRecordKind::Web => "web",
    }
}

pub(crate) fn derive_triad_part_id(
    kind: ConversationRecordKind,
    turn_id: &str,
    part_index: i64,
) -> String {
    match kind {
        ConversationRecordKind::Session => derive_conversation_part_id(turn_id, part_index),
        ConversationRecordKind::Web => {
            derive_standard_part_id("web-record-part", turn_id, part_index)
        }
    }
}

/// Extracts all derived triad part keys (process items + optional non-empty response)
/// for a single turn row.
pub(crate) fn extract_triad_part_key_rows(
    kind: ConversationRecordKind,
    session_id: &str,
    turn_id: &str,
    process_json: Option<&str>,
    response: Option<&str>,
) -> Vec<TriadPartKeyRow> {
    let record_kind = record_kind_key(kind);
    let process: Option<TurnProcess> = process_json.and_then(|s| serde_json::from_str(s).ok());
    let mut rows = Vec::new();

    if let Some(ref p) = process {
        rows.reserve(p.items.len() + 1);
        for item in &p.items {
            let full_id = derive_triad_part_id(kind, turn_id, item.seq);
            if let Some(id_key) = derive_part_id_key(&full_id) {
                rows.push(TriadPartKeyRow {
                    record_kind,
                    id_key,
                    session_id: session_id.to_string(),
                    turn_id: turn_id.to_string(),
                    part_index: item.seq,
                    is_response: false,
                });
            }
        }
    }

    if let Some(resp) = response {
        if !resp.trim().is_empty() {
            let max_seq = process
                .as_ref()
                .and_then(|p| p.items.iter().map(|i| i.seq).max())
                .unwrap_or(-1);
            let resp_seq = process
                .as_ref()
                .and_then(|p| p.response_seq)
                .unwrap_or(max_seq + 1);
            let full_id = derive_triad_part_id(kind, turn_id, resp_seq);
            if let Some(id_key) = derive_part_id_key(&full_id) {
                rows.push(TriadPartKeyRow {
                    record_kind,
                    id_key,
                    session_id: session_id.to_string(),
                    turn_id: turn_id.to_string(),
                    part_index: resp_seq,
                    is_response: true,
                });
            }
        }
    }

    rows
}

pub(crate) async fn delete_triad_part_keys_for_session_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<()> {
    sqlx::query(
        "DELETE FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND session_id = ?2",
    )
    .bind(record_kind_key(kind))
    .bind(session_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn delete_triad_part_keys_for_sessions_json_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    session_ids_json: &str,
) -> StoreResult<()> {
    sqlx::query(
        "DELETE FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND session_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(record_kind_key(kind))
    .bind(session_ids_json)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn delete_triad_part_keys_for_source_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    source_id: &str,
) -> StoreResult<()> {
    let sessions_table = match kind {
        ConversationRecordKind::Session => "conversation_sessions",
        ConversationRecordKind::Web => "web_record_sessions",
    };
    let sql = format!(
        "DELETE FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND session_id IN (SELECT id FROM {sessions_table} WHERE source_id = ?2)"
    );
    sqlx::query(AssertSqlSafe(sql))
        .bind(record_kind_key(kind))
        .bind(source_id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn delete_triad_part_keys_for_turn_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    turn_id: &str,
) -> StoreResult<()> {
    sqlx::query(
        "DELETE FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND turn_id = ?2",
    )
    .bind(record_kind_key(kind))
    .bind(turn_id)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn delete_orphan_triad_part_keys_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
) -> StoreResult<()> {
    let turns_table = match kind {
        ConversationRecordKind::Session => "conversation_turns",
        ConversationRecordKind::Web => "web_record_turns",
    };
    let sql = format!(
        "DELETE FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND NOT EXISTS (\
             SELECT 1 FROM {turns_table} t WHERE t.id = conversation_triad_part_keys.turn_id\
         )"
    );
    sqlx::query(AssertSqlSafe(sql))
        .bind(record_kind_key(kind))
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn insert_triad_part_keys_tx(
    tx: &mut Transaction<'_, Sqlite>,
    rows: &[TriadPartKeyRow],
) -> StoreResult<()> {
    for chunk in rows.chunks(INSERT_CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(
            "INSERT OR REPLACE INTO conversation_triad_part_keys \
             (record_kind, id_key, session_id, turn_id, part_index, is_response) ",
        );
        builder.push_values(chunk, |mut b, row| {
            b.push_bind(row.record_kind)
                .push_bind(row.id_key.as_slice())
                .push_bind(&row.session_id)
                .push_bind(&row.turn_id)
                .push_bind(row.part_index)
                .push_bind(i64::from(row.is_response));
        });
        builder
            .build()
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    }
    Ok(())
}

pub(crate) async fn lookup_triad_part_keys_by_exact_key(
    executor: impl sqlx::Executor<'_, Database = Sqlite>,
    kind: ConversationRecordKind,
    id_key: &[u8; 8],
) -> StoreResult<Vec<TriadPartKeyMatch>> {
    let rows = sqlx::query(
        "SELECT record_kind, id_key, session_id, turn_id, part_index, is_response \
         FROM conversation_triad_part_keys \
         WHERE record_kind = ?1 AND id_key = ?2 \
         LIMIT 11",
    )
    .bind(record_kind_key(kind))
    .bind(id_key.as_slice())
    .fetch_all(executor)
    .await
    .map_err(StoreError::external)?;
    decode_key_matches(kind, rows)
}

pub(crate) async fn lookup_triad_part_keys_by_range(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    low: &[u8; 8],
    high: Option<&[u8; 8]>,
) -> StoreResult<Vec<TriadPartKeyMatch>> {
    let rows = match high {
        Some(high) => sqlx::query(
            "SELECT record_kind, id_key, session_id, turn_id, part_index, is_response \
             FROM conversation_triad_part_keys \
             WHERE record_kind = ?1 AND id_key >= ?2 AND id_key < ?3 \
             LIMIT 11",
        )
        .bind(record_kind_key(kind))
        .bind(low.as_slice())
        .bind(high.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?,
        None => sqlx::query(
            "SELECT record_kind, id_key, session_id, turn_id, part_index, is_response \
             FROM conversation_triad_part_keys \
             WHERE record_kind = ?1 AND id_key >= ?2 \
             LIMIT 11",
        )
        .bind(record_kind_key(kind))
        .bind(low.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?,
    };
    decode_key_matches(kind, rows)
}

fn decode_key_matches(
    kind: ConversationRecordKind,
    rows: Vec<sqlx::sqlite::SqliteRow>,
) -> StoreResult<Vec<TriadPartKeyMatch>> {
    let label = record_kind_key(kind);
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let key_vec: Vec<u8> = row.try_get("id_key").map_err(StoreError::external)?;
        let Ok(id_key) = <[u8; 8]>::try_from(key_vec.as_slice()) else {
            continue;
        };
        let is_response: i64 = row.try_get("is_response").map_err(StoreError::external)?;
        out.push(TriadPartKeyMatch {
            record_kind: label,
            id_key,
            session_id: row.try_get("session_id").map_err(StoreError::external)?,
            turn_id: row.try_get("turn_id").map_err(StoreError::external)?,
            part_index: row.try_get("part_index").map_err(StoreError::external)?,
            is_response: is_response != 0,
        });
    }
    Ok(out)
}

async fn is_backfill_done(pool: &SqlitePool) -> StoreResult<bool> {
    if !table_exists(pool, "app_settings").await? {
        return Ok(false);
    }
    let raw: Option<String> =
        sqlx::query_scalar("SELECT settings_json FROM app_settings WHERE settings_id = ?1")
            .bind(BACKFILL_MARKER_ID)
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?;
    Ok(raw
        .as_deref()
        .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
        .is_some_and(|json| {
            json.get("status").and_then(|v| v.as_str()) == Some("done")
                && json.get("version").and_then(|v| v.as_i64()) == Some(BACKFILL_VERSION)
        }))
}

async fn write_backfill_marker(pool: &SqlitePool, keys_inserted: usize) -> StoreResult<()> {
    if !table_exists(pool, "app_settings").await? {
        return Ok(());
    }
    let payload = serde_json::json!({
        "status": "done",
        "version": BACKFILL_VERSION,
        "keys_inserted": keys_inserted,
        "completed_at": chrono::Utc::now().to_rfc3339(),
    });
    let mut tx = begin_immediate(pool).await?;
    sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) \
         VALUES (?1, 1, ?2, ?3) \
         ON CONFLICT(settings_id) DO UPDATE SET \
            schema_version = excluded.schema_version, \
            settings_json = excluded.settings_json, \
            updated_at = excluded.updated_at",
    )
    .bind(BACKFILL_MARKER_ID)
    .bind(payload.to_string())
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

/// One-time paginated backfill of `conversation_triad_part_keys` guarded by a
/// permanent `app_settings` marker (does not bump `state_revisions`).
pub(crate) async fn backfill_conversation_triad_part_keys(
    pool: &SqlitePool,
) -> StoreResult<usize> {
    if !table_exists(pool, "conversation_triad_part_keys").await? {
        return Ok(0);
    }
    if is_backfill_done(pool).await? {
        return Ok(0);
    }

    let mut total_inserted = 0usize;
    for (kind, turns_table) in [
        (ConversationRecordKind::Session, "conversation_turns"),
        (ConversationRecordKind::Web, "web_record_turns"),
    ] {
        if !table_exists(pool, turns_table).await? {
            continue;
        }
        let mut last_rowid: Option<i64> = None;
        loop {
            let rows = match last_rowid {
                Some(cursor) => {
                    let sql = format!(
                        "SELECT rowid, session_id, id, process, response \
                         FROM {turns_table} \
                         WHERE rowid > ?1 AND (process IS NOT NULL OR response IS NOT NULL) \
                         ORDER BY rowid ASC LIMIT ?2"
                    );
                    sqlx::query(AssertSqlSafe(sql))
                        .bind(cursor)
                        .bind(BACKFILL_BATCH_SIZE)
                        .fetch_all(pool)
                        .await
                        .map_err(StoreError::external)?
                }
                None => {
                    let sql = format!(
                        "SELECT rowid, session_id, id, process, response \
                         FROM {turns_table} \
                         WHERE process IS NOT NULL OR response IS NOT NULL \
                         ORDER BY rowid ASC LIMIT ?1"
                    );
                    sqlx::query(AssertSqlSafe(sql))
                        .bind(BACKFILL_BATCH_SIZE)
                        .fetch_all(pool)
                        .await
                        .map_err(StoreError::external)?
                }
            };
            if rows.is_empty() {
                break;
            }
            let mut batch_keys = Vec::new();
            for row in &rows {
                last_rowid = Some(row.try_get("rowid").map_err(StoreError::external)?);
                let session_id: String = row.try_get("session_id").map_err(StoreError::external)?;
                let turn_id: String = row.try_get("id").map_err(StoreError::external)?;
                let process: Option<String> =
                    row.try_get("process").map_err(StoreError::external)?;
                let response: Option<String> =
                    row.try_get("response").map_err(StoreError::external)?;
                batch_keys.extend(extract_triad_part_key_rows(
                    kind,
                    &session_id,
                    &turn_id,
                    process.as_deref(),
                    response.as_deref(),
                ));
            }
            if !batch_keys.is_empty() {
                let mut tx = begin_immediate(pool).await?;
                insert_triad_part_keys_tx(&mut tx, &batch_keys).await?;
                tx.commit().await.map_err(StoreError::external)?;
                total_inserted += batch_keys.len();
            }
            if (rows.len() as i64) < BACKFILL_BATCH_SIZE {
                break;
            }
        }
    }

    write_backfill_marker(pool, total_inserted).await?;
    Ok(total_inserted)
}

#[cfg(test)]
#[path = "triad_keys_tests.rs"]
mod tests;
