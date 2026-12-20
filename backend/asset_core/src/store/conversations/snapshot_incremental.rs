//! Batch snapshot loading and per-turn `content_hash` incremental append (#489, #492).
//!
//! Phase A reads hot `content_hash` (and warm QA only when preserving missing QA /
//! `force_reparse`), never decompressing cold `*_turn_docs` for unchanged turns.
//! Phase B mutates only changed/inserted/truncated `(session_id, turn_index)` rows
//! without touching `*_translations`.

use std::collections::{HashMap, HashSet};

#[cfg(test)]
use sqlx::SqlitePool;
use sqlx::{AssertSqlSafe, Row, Sqlite, Transaction};

use super::snapshot::{ExistingTurnSnapshot, PreparedTurn};
use super::three_tier::{
    build_session_canonical_id, decode_turn_doc_row, decode_turn_qa_row, insert_three_tier_turn_tx,
    prepare_three_tier_turn, refresh_session_hot_stats_tx, PreparedThreeTierTurn, ThreeTierTables,
};
use crate::backend::domain::conversations::id::{
    derive_turn_id, split_session_id_for_storage, SessionIdBytes, SessionIdTail,
};
use crate::backend::domain::conversations::triad::TriadPart;
use crate::backend::domain::conversations::turn_doc::{StoredTurnPart, TurnDocV1, TurnQaV1};
use crate::backend::domain::{ConversationRecordKind, ConversationTurn, TurnUsage};
use crate::backend::store::{StoreError, StoreResult};

#[derive(Debug, Clone)]
pub(crate) struct PreparedTurnUpsert {
    pub(crate) three_tier: PreparedThreeTierTurn,
    pub(crate) replaces_existing: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct IncrementalTurnDiff {
    pub(crate) session_id: SessionIdBytes,
    pub(crate) upsert_turns: Vec<PreparedTurnUpsert>,
    pub(crate) delete_turn_indices: Vec<i64>,
}

impl IncrementalTurnDiff {
    pub(crate) fn mutated_turn_count(&self) -> usize {
        self.upsert_turns.len() + self.delete_turn_indices.len()
    }
}

/// Computes minimal per-turn writes by comparing deterministic 32-byte `content_hash`
/// values (excludes volatile `imported_at` and sidecar translations).
pub(crate) fn compute_incremental_turn_diff_by_hash(
    kind: ConversationRecordKind,
    session_id: SessionIdBytes,
    canonical_session_id: &str,
    existing_hashes: &HashMap<i64, [u8; 32]>,
    prepared: &[PreparedTurn],
) -> StoreResult<IncrementalTurnDiff> {
    let sibling_count = prepared.len() as i64;
    let mut seen_indices = HashSet::<i64>::with_capacity(prepared.len());
    let mut upsert_turns = Vec::new();

    for entry in prepared {
        let idx = entry.turn.turn_index;
        seen_indices.insert(idx);
        let three_tier =
            prepare_three_tier_turn(kind, session_id, canonical_session_id, entry, sibling_count)?;
        if let Some(old_hash) = existing_hashes.get(&idx) {
            if *old_hash == three_tier.meta.content_hash {
                continue;
            }
            upsert_turns.push(PreparedTurnUpsert {
                three_tier,
                replaces_existing: true,
            });
        } else {
            upsert_turns.push(PreparedTurnUpsert {
                three_tier,
                replaces_existing: false,
            });
        }
    }

    let mut delete_turn_indices = Vec::new();
    for idx in existing_hashes.keys() {
        if !seen_indices.contains(idx) {
            delete_turn_indices.push(*idx);
        }
    }
    delete_turn_indices.sort_unstable();

    Ok(IncrementalTurnDiff {
        session_id,
        upsert_turns,
        delete_turn_indices,
    })
}

/// Computes minimal per-turn writes from loaded `ExistingTurnSnapshot`s (used by
/// `import_single_session_sqlx_tx` and tests).
pub(crate) fn compute_incremental_turn_diff(
    kind: ConversationRecordKind,
    existing_turns: &[ExistingTurnSnapshot],
    prepared: Vec<PreparedTurn>,
) -> IncrementalTurnDiff {
    let sample = existing_turns
        .first()
        .map(|s| s.turn.session_id.as_str())
        .or_else(|| prepared.first().map(|p| p.turn.session_id.as_str()))
        .unwrap_or_default();
    let (session_id, _) = split_session_id_for_storage(sample, "", "");
    let sibling_count = existing_turns.len() as i64;
    let mut existing_hashes = HashMap::<i64, [u8; 32]>::with_capacity(existing_turns.len());
    for snap in existing_turns {
        let p = PreparedTurn {
            turn: snap.turn.clone(),
            parts: snap.parts.clone(),
        };
        if let Ok(tt) = prepare_three_tier_turn(kind, session_id, sample, &p, sibling_count) {
            existing_hashes.insert(snap.turn.turn_index, tt.meta.content_hash);
        }
    }
    compute_incremental_turn_diff_by_hash(kind, session_id, sample, &existing_hashes, &prepared)
        .unwrap_or_else(|_| IncrementalTurnDiff {
            session_id,
            ..Default::default()
        })
}

/// Applies only changed, inserted, and truncated turns inside an active write tx.
/// Unchanged historical turns incur zero DML; `*_translations` is never deleted.
pub(crate) async fn apply_incremental_session_snapshot_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    diff: &IncrementalTurnDiff,
) -> StoreResult<()> {
    if diff.upsert_turns.is_empty() && diff.delete_turn_indices.is_empty() {
        return Ok(());
    }
    let tables = ThreeTierTables::for_kind(kind);
    let mut indices_to_delete: Vec<i64> = Vec::with_capacity(
        diff.delete_turn_indices.len()
            + diff
                .upsert_turns
                .iter()
                .filter(|u| u.replaces_existing)
                .count(),
    );
    indices_to_delete.extend_from_slice(&diff.delete_turn_indices);
    for upsert in &diff.upsert_turns {
        if upsert.replaces_existing {
            indices_to_delete.push(upsert.three_tier.meta.turn_index);
        }
    }

    if !indices_to_delete.is_empty() {
        let idx_json = serde_json::to_string(&indices_to_delete).map_err(StoreError::external)?;
        let delete_sql = format!(
            "DELETE FROM {} WHERE session_id = ?1 AND turn_index IN (SELECT value FROM json_each(?2))",
            tables.turns
        );
        sqlx::query(AssertSqlSafe(delete_sql))
            .bind(diff.session_id.as_slice())
            .bind(&idx_json)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    }

    for upsert in &diff.upsert_turns {
        insert_three_tier_turn_tx(tx, kind, &upsert.three_tier).await?;
    }
    refresh_session_hot_stats_tx(tx, kind, &diff.session_id).await?;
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

/// Loads stored `source_fingerprint`s keyed by `external_id` in a single query.
#[allow(dead_code)]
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

/// Batch-loads hot `content_hash` values for many sessions (zero cold doc decompression!).
pub(crate) async fn load_existing_turn_hashes_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_ids: &[SessionIdBytes],
) -> StoreResult<HashMap<SessionIdBytes, HashMap<i64, [u8; 32]>>> {
    let mut out = HashMap::<SessionIdBytes, HashMap<i64, [u8; 32]>>::new();
    if session_ids.is_empty() {
        return Ok(out);
    }
    let tables = ThreeTierTables::for_kind(kind);
    let mut builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT session_id, turn_index, content_hash FROM {} WHERE session_id IN (",
        tables.turns
    ));
    let mut sep = builder.separated(", ");
    for sid in session_ids {
        sep.push_bind(sid.as_slice());
    }
    sep.push_unseparated(")");
    let rows = builder
        .build()
        .fetch_all(conn)
        .await
        .map_err(StoreError::external)?;
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let hash_vec: Vec<u8> = row.try_get("content_hash").map_err(StoreError::external)?;
        let (Ok(sid), Ok(hash)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            <[u8; 32]>::try_from(hash_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        out.entry(sid).or_default().insert(turn_index, hash);
    }
    Ok(out)
}

/// Batch-loads existing snapshots for many sessions inside the caller's MVCC snapshot.
pub(crate) async fn load_existing_session_snapshots_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_ids: &[String],
) -> StoreResult<HashMap<String, (Option<String>, Vec<ExistingTurnSnapshot>)>> {
    let mut out = HashMap::<String, (Option<String>, Vec<ExistingTurnSnapshot>)>::new();
    if session_ids.is_empty() {
        return Ok(out);
    }
    let tables = ThreeTierTables::for_kind(kind);
    let mut bin_ids = Vec::with_capacity(session_ids.len());
    let mut canonical_by_bytes = HashMap::<SessionIdBytes, String>::new();
    for s in session_ids {
        if let Some((head, tail)) =
            crate::backend::domain::conversations::id::parse_canonical_session_id_parts(s)
        {
            bin_ids.push(head);
            canonical_by_bytes.insert(head, build_session_canonical_id(kind, &head, &tail));
        }
    }
    if bin_ids.is_empty() {
        return Ok(out);
    }

    if matches!(kind, ConversationRecordKind::Session) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT session_id, source_fingerprint FROM conversation_sessions WHERE session_id IN (",
        );
        let mut sep = builder.separated(", ");
        for sid in &bin_ids {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        let rows = builder
            .build()
            .fetch_all(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        for r in rows {
            let sid_vec: Vec<u8> = r.try_get("session_id").map_err(StoreError::external)?;
            let Ok(sid) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
                continue;
            };
            let fp: Option<String> = r
                .try_get("source_fingerprint")
                .map_err(StoreError::external)?;
            if let Some(canonical) = canonical_by_bytes.get(&sid) {
                out.insert(canonical.clone(), (fp, Vec::new()));
            }
        }
    } else {
        for canonical in canonical_by_bytes.values() {
            out.insert(canonical.clone(), (None, Vec::new()));
        }
    }

    let mut qa_builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT session_id, turn_index, codec, qa_blob FROM {} WHERE session_id IN (",
        tables.qa
    ));
    let mut sep = qa_builder.separated(", ");
    for sid in &bin_ids {
        sep.push_bind(sid.as_slice());
    }
    sep.push_unseparated(")");
    let qa_rows = qa_builder
        .build()
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let mut qa_map = HashMap::<(SessionIdBytes, i64), TurnQaV1>::new();
    for r in qa_rows {
        let sid_vec: Vec<u8> = r.try_get("session_id").map_err(StoreError::external)?;
        let Ok(sid) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
            continue;
        };
        let idx: i64 = r.try_get("turn_index").map_err(StoreError::external)?;
        qa_map.insert((sid, idx), decode_turn_qa_row(&r)?);
    }

    let mut doc_builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT session_id, turn_index, codec, doc_blob FROM {} WHERE session_id IN (",
        tables.docs
    ));
    let mut sep = doc_builder.separated(", ");
    for sid in &bin_ids {
        sep.push_bind(sid.as_slice());
    }
    sep.push_unseparated(")");
    let doc_rows = doc_builder
        .build()
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let mut doc_map = HashMap::<(SessionIdBytes, i64), TurnDocV1>::new();
    for r in doc_rows {
        let sid_vec: Vec<u8> = r.try_get("session_id").map_err(StoreError::external)?;
        let Ok(sid) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
            continue;
        };
        let idx: i64 = r.try_get("turn_index").map_err(StoreError::external)?;
        doc_map.insert((sid, idx), decode_turn_doc_row(&r)?);
    }

    let usage_col = if tables.has_usage {
        "t.usage_json"
    } else {
        "NULL AS usage_json"
    };
    let mut turn_builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT t.session_id, s.id_hash_tail, t.turn_index, t.parent_turn_idx, \
                t.prompt_kind, t.prompt_tag, t.turn_kind, t.agent_role, t.title, \
                t.started_at, t.ended_at, t.model, t.imported_at, {usage_col} \
         FROM {} t JOIN {} s ON s.session_id = t.session_id WHERE t.session_id IN (",
        tables.turns, tables.sessions
    ));
    let mut sep = turn_builder.separated(", ");
    for sid in &bin_ids {
        sep.push_bind(sid.as_slice());
    }
    sep.push_unseparated(") ORDER BY t.session_id ASC, t.turn_index ASC");
    let turn_rows = turn_builder
        .build()
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    for row in turn_rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(sid), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let canonical_sid = build_session_canonical_id(kind, &sid, &tail);
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let turn_id = derive_turn_id(tables.turn_id_prefix, &canonical_sid, turn_index);
        let qa = qa_map.remove(&(sid, turn_index)).unwrap_or_default();
        let doc = doc_map.remove(&(sid, turn_index)).unwrap_or_default();
        let parent_turn_idx: Option<i64> = row
            .try_get("parent_turn_idx")
            .map_err(StoreError::external)?;
        let parent_turn_id =
            parent_turn_idx.map(|i| derive_turn_id(tables.turn_id_prefix, &canonical_sid, i));
        let process_raw = doc
            .process
            .as_ref()
            .filter(|p| !p.is_empty())
            .and_then(|p| serde_json::to_string(p).ok());
        let usage_json: Option<String> = row.try_get("usage_json").map_err(StoreError::external)?;
        let parts: Vec<TriadPart> = doc
            .parts
            .iter()
            .map(StoredTurnPart::to_triad_part)
            .collect();

        out.entry(canonical_sid.clone())
            .or_insert_with(|| (None, Vec::new()))
            .1
            .push(ExistingTurnSnapshot {
                turn: ConversationTurn {
                    id: turn_id,
                    session_id: canonical_sid,
                    turn_index,
                    prompt: qa.p,
                    title: row.try_get("title").map_err(StoreError::external)?,
                    started_at: row.try_get("started_at").map_err(StoreError::external)?,
                    ended_at: row.try_get("ended_at").map_err(StoreError::external)?,
                    imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
                    model: row.try_get("model").map_err(StoreError::external)?,
                    process: process_raw,
                    response: qa.r,
                    turn_kind: row.try_get("turn_kind").map_err(StoreError::external)?,
                    agent_role: row.try_get("agent_role").map_err(StoreError::external)?,
                    parent_turn_id,
                    usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
                    prompt_kind: row.try_get("prompt_kind").map_err(StoreError::external)?,
                    prompt_tag: row.try_get("prompt_tag").map_err(StoreError::external)?,
                },
                parts,
            });
    }
    Ok(out)
}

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
