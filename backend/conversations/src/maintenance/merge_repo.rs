//! Cross-device conflict-free `ATTACH DATABASE` merge engine for 3-tier
//! conversation and web-record storage (#493).
//!
//! Guarantees:
//! - Zero FK remapping via deterministic `session_id BLOB(16)` primary keys.
//! - Disjoint sessions always coexist (never fuzzy-matched by prompt text).
//! - Overlapping sessions resolve whole-package by strict total order
//!   `(turn_count, COALESCE(updated_at, ''), imported_at, metadata..., turns_digest)`.
//! - Translations resolve independently per `(session_id, content_hash)` via LWW
//!   `(updated_at, translated_text)`.
//! - Never executes `DELETE` or `INSERT OR REPLACE` on `*_sessions`, preserving
//!   `*_translations` and any future extension tables referencing `session_id`.

use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, Row, SqliteConnection};
use uuid::Uuid;

use super::merge_sql::*;
use crate::model::id::{SessionIdBytes, SessionIdTail};
use crate::model::ConversationRecordKind;
use crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx;
use crate::storage::three_tier::turn_io::build_session_canonical_id;
use crate::storage::three_tier::ThreeTierTables;
use asset_core::contracts::StateDomain;
use asset_core::db::database_pool::{
    begin_immediate_on_connection, begin_read_snapshot_on_connection, is_retryable_db_lock_message,
    Database,
};
use asset_core::db::state_revisions::bump_state_revision_sqlx;
use asset_core::db::{StoreError, StoreResult};
use asset_core::events::outbox_repo::append_outbox_event_returning_seq_sqlx_tx;
use asset_core::events::DomainEvent;

const MERGE_LOCK_MAX_ATTEMPTS: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMergeFamilyCounts {
    pub peer_sessions: usize,
    pub sessions_inserted: usize,
    pub sessions_replaced: usize,
    pub sessions_kept: usize,
    pub turns_written: usize,
    pub part_index_written: usize,
    pub translations_inserted: usize,
    pub translations_updated: usize,
    pub translations_kept: usize,
}

impl ConversationMergeFamilyCounts {
    pub fn has_session_changes(&self) -> bool {
        self.sessions_inserted > 0 || self.sessions_replaced > 0
    }

    pub fn has_translation_changes(&self) -> bool {
        self.translations_inserted > 0 || self.translations_updated > 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationDatabaseMergeStoreReport {
    pub dry_run: bool,
    pub peer_db_path: String,
    pub conversations: ConversationMergeFamilyCounts,
    pub web_records: ConversationMergeFamilyCounts,
    pub changed_session_ids: Vec<String>,
    pub state_revision_bumped: bool,
    pub search_source_revision: Option<i64>,
    pub outbox_seq: Option<i64>,
    pub merge_duration_ms: u64,
}

async fn apply_family_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
) -> StoreResult<(ConversationMergeFamilyCounts, Vec<String>)> {
    let tables = ThreeTierTables::for_kind(kind);
    let peer_has_invocations =
        !tables.is_web && peer_has_table(conn, "conversation_skill_invocations").await?;
    let plan = plan_table_name(kind);
    let case_sql = session_action_case_sql(tables, peer_has_invocations);

    sqlx::query(AssertSqlSafe(format!("DROP TABLE IF EXISTS temp.{plan}")))
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    sqlx::query(AssertSqlSafe(format!(
        "CREATE TEMP TABLE {plan} (session_id BLOB PRIMARY KEY, action TEXT NOT NULL) WITHOUT ROWID"
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO temp.{plan} (session_id, action) \
         SELECT p.session_id, {case_sql} \
         FROM peer.{s} p \
         LEFT JOIN main.{s} m ON m.session_id = p.session_id",
        s = tables.sessions
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    let (peer_sessions, inserted, replaced, kept): (i64, i64, i64, i64) =
        sqlx::query_as(AssertSqlSafe(format!(
            "SELECT COUNT(*), \
                COALESCE(SUM(CASE WHEN action = 'insert' THEN 1 ELSE 0 END), 0), \
                COALESCE(SUM(CASE WHEN action = 'replace' THEN 1 ELSE 0 END), 0), \
                COALESCE(SUM(CASE WHEN action = 'keep' THEN 1 ELSE 0 END), 0) \
             FROM temp.{plan}"
        )))
        .fetch_one(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    if inserted > 0 || replaced > 0 {
        upsert_sessions_pass_tx(conn, tables, plan).await?;
        if replaced > 0 {
            if !tables.is_web {
                sqlx::query(AssertSqlSafe(format!(
                    "DELETE FROM main.conversation_skill_invocations \
                     WHERE session_id IN (SELECT session_id FROM temp.{plan} WHERE action = 'replace')"
                )))
                .execute(&mut *conn)
                .await
                .map_err(StoreError::external)?;
            }
            sqlx::query(AssertSqlSafe(format!(
                "DELETE FROM main.{t} \
                 WHERE session_id IN (SELECT session_id FROM temp.{plan} WHERE action = 'replace')",
                t = tables.turns
            )))
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        }
    }

    let (turns_written, part_index_written) = if inserted > 0 || replaced > 0 {
        copy_turn_subtree_tx(conn, tables, plan).await?
    } else {
        (0, 0)
    };

    let (translations_inserted, translations_updated, translations_kept) =
        count_translation_actions_tx(conn, tables, false).await?;
    if translations_inserted > 0 || translations_updated > 0 {
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO main.{tr} (session_id, content_hash, translated_text, updated_at) \
             SELECT pt.session_id, pt.content_hash, pt.translated_text, pt.updated_at \
             FROM peer.{tr} pt \
             WHERE EXISTS (SELECT 1 FROM main.{s} ms WHERE ms.session_id = pt.session_id) \
             ON CONFLICT(session_id, content_hash) DO UPDATE SET \
                translated_text = excluded.translated_text, \
                updated_at = excluded.updated_at \
             WHERE excluded.updated_at > main.{tr}.updated_at \
                OR (excluded.updated_at = main.{tr}.updated_at \
                    AND excluded.translated_text > main.{tr}.translated_text)",
            tr = tables.translations,
            s = tables.sessions
        )))
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    }

    let changed_ids = if inserted > 0 || replaced > 0 {
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT m.session_id, m.id_hash_tail \
             FROM main.{s} m \
             JOIN temp.{plan} pl ON pl.session_id = m.session_id \
             WHERE pl.action IN ('insert', 'replace')",
            s = tables.sessions
        )))
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            let head_vec: Vec<u8> = row.try_get(0).map_err(StoreError::external)?;
            let tail_vec: Vec<u8> = row.try_get(1).map_err(StoreError::external)?;
            if let (Ok(head), Ok(tail)) = (
                SessionIdBytes::try_from(head_vec.as_slice()),
                SessionIdTail::try_from(tail_vec.as_slice()),
            ) {
                ids.push(build_session_canonical_id(kind, &head, &tail));
            }
        }
        ids
    } else {
        Vec::new()
    };

    Ok((
        ConversationMergeFamilyCounts {
            peer_sessions: usize::try_from(peer_sessions).unwrap_or(0),
            sessions_inserted: usize::try_from(inserted).unwrap_or(0),
            sessions_replaced: usize::try_from(replaced).unwrap_or(0),
            sessions_kept: usize::try_from(kept).unwrap_or(0),
            turns_written,
            part_index_written,
            translations_inserted,
            translations_updated,
            translations_kept,
        },
        changed_ids,
    ))
}

async fn copy_turn_subtree_tx(
    conn: &mut sqlx::SqliteConnection,
    tables: ThreeTierTables,
    plan: &str,
) -> StoreResult<(usize, usize)> {
    let turn_cols = if tables.has_usage {
        "session_id, turn_index, id_key, parent_turn_idx, prompt_kind, prompt_tag, \
         turn_kind, agent_role, title, started_at, ended_at, imported_at, model, usage_json, \
         qa_chars, detail_chars, cards_count, activity_flags, answer_part_idx, content_hash"
    } else {
        "session_id, turn_index, id_key, parent_turn_idx, prompt_kind, prompt_tag, \
         turn_kind, agent_role, title, started_at, ended_at, imported_at, model, \
         qa_chars, detail_chars, cards_count, activity_flags, answer_part_idx, content_hash"
    };
    let turn_select = if tables.has_usage {
        "t.session_id, t.turn_index, t.id_key, t.parent_turn_idx, t.prompt_kind, t.prompt_tag, \
         t.turn_kind, t.agent_role, t.title, t.started_at, t.ended_at, t.imported_at, t.model, t.usage_json, \
         t.qa_chars, t.detail_chars, t.cards_count, t.activity_flags, t.answer_part_idx, t.content_hash"
    } else {
        "t.session_id, t.turn_index, t.id_key, t.parent_turn_idx, t.prompt_kind, t.prompt_tag, \
         t.turn_kind, t.agent_role, t.title, t.started_at, t.ended_at, t.imported_at, t.model, \
         t.qa_chars, t.detail_chars, t.cards_count, t.activity_flags, t.answer_part_idx, t.content_hash"
    };
    let turns_res = sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO main.{t} ({turn_cols}) \
         SELECT {turn_select} \
         FROM peer.{t} t \
         JOIN temp.{plan} pl ON pl.session_id = t.session_id \
         WHERE pl.action IN ('insert', 'replace')",
        t = tables.turns
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO main.{qa} (session_id, turn_index, codec, qa_blob) \
         SELECT q.session_id, q.turn_index, q.codec, q.qa_blob \
         FROM peer.{qa} q \
         JOIN temp.{plan} pl ON pl.session_id = q.session_id \
         WHERE pl.action IN ('insert', 'replace')",
        qa = tables.qa
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO main.{docs} (session_id, turn_index, schema_ver, codec, doc_blob) \
         SELECT d.session_id, d.turn_index, d.schema_ver, d.codec, d.doc_blob \
         FROM peer.{docs} d \
         JOIN temp.{plan} pl ON pl.session_id = d.session_id \
         WHERE pl.action IN ('insert', 'replace')",
        docs = tables.docs
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    let parts_res = sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO main.{pi} (id_key, session_id, turn_index, part_index) \
         SELECT pi.id_key, pi.session_id, pi.turn_index, pi.part_index \
         FROM peer.{pi} pi \
         JOIN temp.{plan} pl ON pl.session_id = pi.session_id \
         WHERE pl.action IN ('insert', 'replace')",
        pi = tables.part_index
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    // Copy deterministic Skill invocation links alongside winning session turn subtrees.
    // Machine-local `skill_local_path_remappings` is NEVER read or written during merge.
    if !tables.is_web && peer_has_table(conn, "conversation_skill_invocations").await? {
        sqlx::query(AssertSqlSafe(format!(
            "INSERT OR REPLACE INTO main.conversation_skill_invocations \
                (session_id, turn_index, occurrence_index, char_start, char_end, \
                 skill_slug, syntax_kind, raw_token, raw_skill_path) \
             SELECT s.session_id, s.turn_index, s.occurrence_index, s.char_start, s.char_end, \
                    s.skill_slug, s.syntax_kind, s.raw_token, s.raw_skill_path \
             FROM peer.conversation_skill_invocations s \
             JOIN temp.{plan} pl ON pl.session_id = s.session_id \
             WHERE pl.action IN ('insert', 'replace')"
        )))
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    }

    Ok((
        usize::try_from(turns_res.rows_affected()).unwrap_or(0),
        usize::try_from(parts_res.rows_affected()).unwrap_or(0),
    ))
}

async fn cleanup_attached_peer(conn: &mut SqliteConnection) -> bool {
    let _ = sqlx::query("DROP TABLE IF EXISTS temp._merge_plan_conv")
        .execute(&mut *conn)
        .await;
    let _ = sqlx::query("DROP TABLE IF EXISTS temp._merge_plan_web")
        .execute(&mut *conn)
        .await;
    sqlx::query("DETACH DATABASE peer")
        .execute(&mut *conn)
        .await
        .is_ok()
}

/// Preview or apply a conflict-free `ATTACH DATABASE` merge from `peer_db_path`
/// into `database` using a single pooled write connection with unconditional `DETACH`.
pub async fn merge_conversation_database_sqlx(
    database: &Database,
    target_db_path: &Path,
    peer_db_path: &Path,
    dry_run: bool,
) -> StoreResult<ConversationDatabaseMergeStoreReport> {
    let started = Instant::now();
    let canonical_peer = validate_peer_db_path(target_db_path, peer_db_path)?;
    let peer_str = canonical_peer.to_string_lossy().to_string();

    let mut conn = database
        .write_pool()?
        .acquire()
        .await
        .map_err(StoreError::external)?;

    // Defensively clear any stale attachment left by an earlier cancelled future.
    let _ = sqlx::query("DETACH DATABASE peer")
        .execute(&mut *conn)
        .await;

    if let Err(err) = sqlx::query("ATTACH DATABASE ?1 AS peer")
        .bind(&peer_str)
        .execute(&mut *conn)
        .await
    {
        return Err(StoreError::external(format!(
            "failed to attach peer database {}: {err}",
            canonical_peer.display()
        )));
    }

    // Never set `PRAGMA peer.query_only = ON`: in SQLite it is connection-wide and
    // would block writes to `main`. Read-only access to `peer` is enforced by SQL.
    let outcome: StoreResult<ConversationDatabaseMergeStoreReport> = async {
        validate_peer_schema_on_connection(&mut conn).await?;
        if dry_run {
            let mut tx = begin_read_snapshot_on_connection(&mut conn).await?;
            let res: StoreResult<(ConversationMergeFamilyCounts, ConversationMergeFamilyCounts)> =
                async {
                    let conv = preview_family_tx(&mut tx, ConversationRecordKind::Session).await?;
                    let web = preview_family_tx(&mut tx, ConversationRecordKind::Web).await?;
                    Ok((conv, web))
                }
                .await;
            let _ = tx.rollback().await;
            let (conversations, web_records) = res?;
            return Ok(ConversationDatabaseMergeStoreReport {
                dry_run: true,
                peer_db_path: peer_str.clone(),
                conversations,
                web_records,
                changed_session_ids: Vec::new(),
                state_revision_bumped: false,
                search_source_revision: None,
                outbox_seq: None,
                merge_duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            });
        }

        let mut attempt = 0usize;
        loop {
            attempt += 1;
            let mut tx = match begin_immediate_on_connection(&mut conn).await {
                Ok(tx) => tx,
                Err(err)
                    if attempt < MERGE_LOCK_MAX_ATTEMPTS
                        && is_retryable_db_lock_message(&err.to_string()) =>
                {
                    tokio::time::sleep(Duration::from_millis(50 + (attempt as u64) * 80)).await;
                    continue;
                }
                Err(err) => return Err(err),
            };
            let inner_res: StoreResult<_> = async {
                let (conversations, mut changed_ids) =
                    apply_family_tx(&mut tx, ConversationRecordKind::Session).await?;
                let (web_records, web_changed_ids) =
                    apply_family_tx(&mut tx, ConversationRecordKind::Web).await?;
                changed_ids.extend(web_changed_ids);
                changed_ids.sort();
                changed_ids.dedup();

                let any_change = conversations.has_session_changes()
                    || conversations.has_translation_changes()
                    || web_records.has_session_changes()
                    || web_records.has_translation_changes();
                if any_change {
                    bump_state_revision_sqlx(&mut tx, StateDomain::Conversations).await?;
                }

                let (search_source_revision, outbox_seq) = if !changed_ids.is_empty() {
                    let rev = bump_conversation_search_source_revision_sqlx_tx(&mut tx).await?;
                    let run_id = format!("merge-{}", Uuid::new_v4().simple());
                    let event = DomainEvent::conversation_source_committed(
                        &run_id,
                        "conversation-merge",
                        rev,
                        changed_ids.clone(),
                    );
                    let envelope = event.to_outbox_envelope().map_err(StoreError::external)?;
                    let seq = append_outbox_event_returning_seq_sqlx_tx(&mut tx, &envelope).await?;
                    (Some(rev), Some(seq))
                } else {
                    (None, None)
                };
                Ok((
                    conversations,
                    web_records,
                    changed_ids,
                    any_change,
                    search_source_revision,
                    outbox_seq,
                ))
            }
            .await;

            match inner_res {
                Ok((
                    conversations,
                    web_records,
                    changed_session_ids,
                    state_revision_bumped,
                    search_source_revision,
                    outbox_seq,
                )) => {
                    tx.commit().await.map_err(StoreError::external)?;
                    return Ok(ConversationDatabaseMergeStoreReport {
                        dry_run: false,
                        peer_db_path: peer_str.clone(),
                        conversations,
                        web_records,
                        changed_session_ids,
                        state_revision_bumped,
                        search_source_revision,
                        outbox_seq,
                        merge_duration_ms: u64::try_from(started.elapsed().as_millis())
                            .unwrap_or(u64::MAX),
                    });
                }
                Err(err) => {
                    let _ = tx.rollback().await;
                    return Err(err);
                }
            }
        }
    }
    .await;

    let detached_ok = cleanup_attached_peer(&mut conn).await;
    if !detached_ok {
        // Never return a dirty connection with `peer` still attached back to write_pool.
        let _ = conn.close().await;
    }
    outcome
}

#[cfg(test)]
#[path = "merge_repo_tests.rs"]
mod tests;
