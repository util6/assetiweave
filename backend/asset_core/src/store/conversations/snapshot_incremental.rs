//! Batch snapshot loading and per-turn fingerprint incremental append (#489).
//!
//! Eliminates N+1 reads during conversation import and avoids deleting/rewriting
//! unchanged historical turns when a session only appends or updates its tail.

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};
#[cfg(test)]
use sqlx::SqlitePool;
use sqlx::{AssertSqlSafe, Row, Sqlite, Transaction};

use super::conversation_repo::triad_keys::{
    delete_triad_part_keys_for_turn_tx, extract_triad_part_key_rows, insert_triad_part_keys_tx,
    TriadPartKeyRow,
};
use super::snapshot::{
    insert_parts_sqlx_tx, insert_turn_sqlx_tx, ExistingTurnSnapshot, PreparedTurn,
};
use crate::backend::domain::conversations::triad::{TriadPart, TurnProcess};
use crate::backend::domain::{ConversationRecordKind, ConversationTurn, TurnUsage};
use crate::backend::store::{StoreError, StoreResult};

#[derive(Debug, Clone)]
pub(crate) struct PreparedTurnUpsert {
    pub(crate) prepared: PreparedTurn,
    pub(crate) triad_keys: Vec<TriadPartKeyRow>,
    /// Present when an existing row at this `turn_index` must be replaced.
    pub(crate) replaced_turn_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct IncrementalTurnDiff {
    pub(crate) upsert_turns: Vec<PreparedTurnUpsert>,
    pub(crate) delete_turn_ids: Vec<String>,
}

impl IncrementalTurnDiff {
    pub(crate) fn mutated_turn_count(&self) -> usize {
        self.upsert_turns.len() + self.delete_turn_ids.len()
    }
}

/// Deterministic SHA-256 fingerprint covering every durable column of a turn
/// and its ordered parts. Intentionally excludes volatile `imported_at`.
pub(crate) fn turn_snapshot_fingerprint(turn: &ConversationTurn, parts: &[TriadPart]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_str(&mut hasher, &turn.id);
    hasher.update(turn.turn_index.to_le_bytes());
    hash_str(&mut hasher, &turn.prompt);
    hash_opt_str(&mut hasher, turn.process.as_deref());
    hash_opt_str(&mut hasher, turn.response.as_deref());
    hash_str(&mut hasher, &turn.started_at);
    hash_opt_str(&mut hasher, turn.ended_at.as_deref());
    hash_opt_str(&mut hasher, turn.model.as_deref());
    let usage_encoded = turn.usage.as_ref().and_then(TurnUsage::encode_json);
    hash_opt_str(&mut hasher, usage_encoded.as_deref());

    hasher.update((parts.len() as u64).to_le_bytes());
    for part in parts {
        hasher.update(part.part_index.to_le_bytes());
        hash_str(&mut hasher, &part.kind);
        hash_opt_str(&mut hasher, part.content.as_deref());
        hash_opt_str(&mut hasher, part.attrs_json.as_deref());
        hash_opt_str(&mut hasher, part.translated_text.as_deref());
    }
    hasher.finalize().into()
}

fn hash_str(hasher: &mut Sha256, value: &str) {
    hasher.update((value.len() as u64).to_le_bytes());
    hasher.update(value.as_bytes());
}

fn hash_opt_str(hasher: &mut Sha256, value: Option<&str>) {
    match value {
        Some(v) => {
            hasher.update([1u8]);
            hash_str(hasher, v);
        }
        None => hasher.update([0u8]),
    }
}

/// Computes minimal per-turn writes between existing persisted turns and the
/// newly prepared snapshot. Unchanged historical turns incur zero DML.
pub(crate) fn compute_incremental_turn_diff(
    kind: ConversationRecordKind,
    existing_turns: &[ExistingTurnSnapshot],
    prepared: Vec<PreparedTurn>,
) -> IncrementalTurnDiff {
    let mut existing_by_index = HashMap::<i64, (String, [u8; 32])>::with_capacity(existing_turns.len());
    for existing in existing_turns {
        let fp = turn_snapshot_fingerprint(&existing.turn, &existing.parts);
        existing_by_index.insert(existing.turn.turn_index, (existing.turn.id.clone(), fp));
    }

    let mut seen_indices = HashSet::<i64>::with_capacity(prepared.len());
    let mut upsert_turns = Vec::new();

    for entry in prepared {
        let idx = entry.turn.turn_index;
        seen_indices.insert(idx);
        let new_fp = turn_snapshot_fingerprint(&entry.turn, &entry.parts);
        if let Some((old_id, old_fp)) = existing_by_index.get(&idx) {
            if *old_id == entry.turn.id && *old_fp == new_fp {
                continue;
            }
            let triad_keys = extract_triad_part_key_rows(
                kind,
                &entry.turn.session_id,
                &entry.turn.id,
                entry.turn.process.as_deref(),
                entry.turn.response.as_deref(),
            );
            upsert_turns.push(PreparedTurnUpsert {
                prepared: entry,
                triad_keys,
                replaced_turn_id: Some(old_id.clone()),
            });
        } else {
            let triad_keys = extract_triad_part_key_rows(
                kind,
                &entry.turn.session_id,
                &entry.turn.id,
                entry.turn.process.as_deref(),
                entry.turn.response.as_deref(),
            );
            upsert_turns.push(PreparedTurnUpsert {
                prepared: entry,
                triad_keys,
                replaced_turn_id: None,
            });
        }
    }

    let mut delete_turn_ids = Vec::new();
    for existing in existing_turns {
        if !seen_indices.contains(&existing.turn.turn_index) {
            delete_turn_ids.push(existing.turn.id.clone());
        }
    }

    IncrementalTurnDiff {
        upsert_turns,
        delete_turn_ids,
    }
}

/// Applies only the changed, inserted, and truncated turns within an active
/// write transaction. Unchanged historical turns receive 0 DELETE / 0 UPDATE.
pub(crate) async fn apply_incremental_session_snapshot_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    diff: &IncrementalTurnDiff,
) -> StoreResult<()> {
    let tables = kind.record_tables();
    let mut ids_to_delete: Vec<&str> = Vec::with_capacity(
        diff.delete_turn_ids.len()
            + diff.upsert_turns
                .iter()
                .filter(|u| u.replaced_turn_id.is_some())
                .count(),
    );
    for id in &diff.delete_turn_ids {
        ids_to_delete.push(id.as_str());
    }
    for upsert in &diff.upsert_turns {
        if let Some(ref old_id) = upsert.replaced_turn_id {
            ids_to_delete.push(old_id.as_str());
        }
    }

    if !ids_to_delete.is_empty() {
        let ids_json = serde_json::to_string(&ids_to_delete).map_err(StoreError::external)?;
        if ids_to_delete.len() == 1 {
            delete_triad_part_keys_for_turn_tx(tx, kind, ids_to_delete[0]).await?;
        } else {
            sqlx::query(
                "DELETE FROM conversation_triad_part_keys \
                 WHERE record_kind = ?1 AND turn_id IN (SELECT value FROM json_each(?2))",
            )
            .bind(super::conversation_repo::triad_keys::record_kind_key(kind))
            .bind(&ids_json)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
        }

        let delete_parts = format!(
            "DELETE FROM {parts} WHERE turn_id IN (SELECT value FROM json_each(?1))",
            parts = tables.parts
        );
        sqlx::query(AssertSqlSafe(delete_parts))
            .bind(&ids_json)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;

        let delete_turns = format!(
            "DELETE FROM {turns} WHERE id IN (SELECT value FROM json_each(?1))",
            turns = tables.turns
        );
        sqlx::query(AssertSqlSafe(delete_turns))
            .bind(&ids_json)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    }

    let mut all_new_keys = Vec::new();
    for upsert in &diff.upsert_turns {
        insert_turn_sqlx_tx(tx, tables, &upsert.prepared.turn).await?;
        insert_parts_sqlx_tx(tx, tables, &upsert.prepared.turn.id, &upsert.prepared.parts).await?;
        all_new_keys.extend_from_slice(&upsert.triad_keys);
    }
    if !all_new_keys.is_empty() {
        insert_triad_part_keys_tx(tx, &all_new_keys).await?;
    }

    Ok(())
}

/// Loads tombstoned `external_id`s for a source in a single query on an existing connection.
pub(crate) async fn load_cleanup_tombstones_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
    external_ids: &[String],
) -> StoreResult<HashSet<String>> {
    if external_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ext_json = serde_json::to_string(external_ids).map_err(StoreError::external)?;
    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT external_id FROM conversation_cleanup_tombstones \
         WHERE source_id = ?1 AND external_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(source_id)
    .bind(&ext_json)
    .fetch_all(conn)
    .await
    .map_err(StoreError::external)?;
    Ok(rows.into_iter().collect())
}

/// Loads stored `source_fingerprint`s keyed by `external_id` in a single query on an existing connection.
pub(crate) async fn load_existing_session_fingerprints_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
    external_ids: &[String],
) -> StoreResult<HashMap<String, Option<String>>> {
    if external_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let ext_json = serde_json::to_string(external_ids).map_err(StoreError::external)?;
    let rows: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT external_id, source_fingerprint FROM conversation_sessions \
         WHERE source_id = ?1 AND external_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(source_id)
    .bind(&ext_json)
    .fetch_all(conn)
    .await
    .map_err(StoreError::external)?;
    Ok(rows.into_iter().collect())
}

/// Batch-loads existing snapshots for many sessions in exactly 3 SQL queries
/// (sessions, turns, parts) inside the caller's MVCC snapshot connection.
pub(crate) async fn load_existing_session_snapshots_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_ids: &[String],
) -> StoreResult<HashMap<String, (Option<String>, Vec<ExistingTurnSnapshot>)>> {
    let mut out = HashMap::<String, (Option<String>, Vec<ExistingTurnSnapshot>)>::new();
    if session_ids.is_empty() {
        return Ok(out);
    }
    let tables = kind.record_tables();
    let ids_json = serde_json::to_string(session_ids).map_err(StoreError::external)?;

    if matches!(kind, ConversationRecordKind::Session) {
        let rows: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT id, source_fingerprint FROM conversation_sessions \
             WHERE id IN (SELECT value FROM json_each(?1))",
        )
        .bind(&ids_json)
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
        for (id, fp) in rows {
            out.insert(id, (fp, Vec::new()));
        }
    } else {
        for id in session_ids {
            out.insert(id.clone(), (None, Vec::new()));
        }
    }

    let part_sql = if tables.parts_have_attrs {
        format!(
            "SELECT p.turn_id, p.part_index, p.kind, p.content, p.attrs_json, p.translated_text \
             FROM {parts} p \
             JOIN {turns} t ON t.id = p.turn_id \
             WHERE t.session_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY p.turn_id ASC, p.part_index ASC",
            parts = tables.parts,
            turns = tables.turns,
        )
    } else {
        format!(
            "SELECT p.turn_id, p.part_index, p.kind, p.content, NULL AS attrs_json, p.translated_text \
             FROM {parts} p \
             JOIN {turns} t ON t.id = p.turn_id \
             WHERE t.session_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY p.turn_id ASC, p.part_index ASC",
            parts = tables.parts,
            turns = tables.turns,
        )
    };
    let part_rows = sqlx::query(AssertSqlSafe(part_sql))
        .bind(&ids_json)
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    let mut parts_by_turn = HashMap::<String, Vec<TriadPart>>::new();
    for prow in part_rows {
        let turn_id: String = prow.try_get("turn_id").map_err(StoreError::external)?;
        parts_by_turn.entry(turn_id).or_default().push(TriadPart {
            part_index: prow.try_get("part_index").map_err(StoreError::external)?,
            kind: prow.try_get("kind").map_err(StoreError::external)?,
            content: prow.try_get("content").map_err(StoreError::external)?,
            attrs_json: prow.try_get("attrs_json").map_err(StoreError::external)?,
            translated_text: prow
                .try_get("translated_text")
                .map_err(StoreError::external)?,
        });
    }

    let usage_column = if tables.has_usage {
        "usage_json"
    } else {
        "NULL AS usage_json"
    };
    let turn_sql = format!(
        "SELECT id, session_id, turn_index, prompt, process, response, \
                started_at, ended_at, model, imported_at, {usage_column} \
         FROM {turns} \
         WHERE session_id IN (SELECT value FROM json_each(?1)) \
         ORDER BY session_id ASC, turn_index ASC",
        turns = tables.turns,
    );
    let turn_rows = sqlx::query(AssertSqlSafe(turn_sql))
        .bind(&ids_json)
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    for row in turn_rows {
        let turn_id: String = row.try_get("id").map_err(StoreError::external)?;
        let session_id: String = row.try_get("session_id").map_err(StoreError::external)?;
        let process_raw: Option<String> = row.try_get("process").map_err(StoreError::external)?;
        let parsed_process = process_raw
            .as_deref()
            .and_then(|json| serde_json::from_str::<TurnProcess>(json).ok());
        let usage_json: Option<String> = row.try_get("usage_json").map_err(StoreError::external)?;
        let parts = parts_by_turn.remove(&turn_id).unwrap_or_default();
        let snapshot = ExistingTurnSnapshot {
            turn: ConversationTurn {
                id: turn_id,
                session_id: session_id.clone(),
                turn_index: row.try_get("turn_index").map_err(StoreError::external)?,
                prompt: row.try_get("prompt").map_err(StoreError::external)?,
                title: parsed_process.as_ref().and_then(|p| p.title.clone()),
                started_at: row.try_get("started_at").map_err(StoreError::external)?,
                ended_at: row.try_get("ended_at").map_err(StoreError::external)?,
                imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
                model: row.try_get("model").map_err(StoreError::external)?,
                process: process_raw,
                response: row.try_get("response").map_err(StoreError::external)?,
                turn_kind: parsed_process.as_ref().and_then(|p| p.turn_kind.clone()),
                agent_role: parsed_process.as_ref().and_then(|p| p.agent_role.clone()),
                parent_turn_id: parsed_process
                    .as_ref()
                    .and_then(|p| p.parent_turn_id.clone()),
                usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
                prompt_kind: parsed_process.as_ref().and_then(|p| p.prompt_kind.clone()),
                prompt_tag: parsed_process.as_ref().and_then(|p| p.prompt_tag.clone()),
            },
            parts,
        };
        out.entry(session_id)
            .or_insert_with(|| (None, Vec::new()))
            .1
            .push(snapshot);
    }

    Ok(out)
}

/// Batch-loads existing snapshots for many sessions inside a single MVCC read snapshot
/// (`BEGIN DEFERRED`) so concurrent writers cannot cause torn reads across the 3 queries.
#[cfg(test)]
pub(crate) async fn load_existing_session_snapshots_batch_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    session_ids: &[String],
) -> StoreResult<HashMap<String, (Option<String>, Vec<ExistingTurnSnapshot>)>> {
    if session_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut snap = crate::backend::store::begin_read_snapshot(pool).await?;
    let res = load_existing_session_snapshots_batch_conn(&mut snap, kind, session_ids).await;
    let _ = snap.rollback().await;
    res
}

#[cfg(test)]
#[path = "snapshot_incremental_tests.rs"]
mod tests;
