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

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, Row, SqliteConnection};
use uuid::Uuid;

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
const REQUIRED_THREE_TIER_TABLES: &[&str] = &[
    "conversation_sessions",
    "conversation_turns",
    "conversation_turn_qa",
    "conversation_turn_docs",
    "conversation_part_index",
    "conversation_translations",
    "web_record_sessions",
    "web_record_turns",
    "web_record_turn_qa",
    "web_record_turn_docs",
    "web_record_part_index",
    "web_record_translations",
];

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

fn plan_table_name(kind: ConversationRecordKind) -> &'static str {
    match kind {
        ConversationRecordKind::Session => "_merge_plan_conv",
        ConversationRecordKind::Web => "_merge_plan_web",
    }
}

fn validate_peer_db_path(target_db_path: &Path, peer_db_path: &Path) -> StoreResult<PathBuf> {
    if peer_db_path.as_os_str().is_empty() {
        return Err(StoreError::Validation(
            "peer database path must not be empty".to_string(),
        ));
    }
    if !peer_db_path.is_file() {
        return Err(StoreError::NotFound(format!(
            "peer database does not exist or is not a file: {}",
            peer_db_path.display()
        )));
    }
    let canonical_peer = peer_db_path.canonicalize().map_err(|err| {
        StoreError::Validation(format!(
            "failed to resolve peer database path {}: {err}",
            peer_db_path.display()
        ))
    })?;
    if let Ok(canonical_target) = target_db_path.canonicalize() {
        if canonical_peer == canonical_target {
            return Err(StoreError::Validation(
                "peer database must not be the same file as target database".to_string(),
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if let (Ok(tm), Ok(pm)) = (
                std::fs::metadata(&canonical_target),
                std::fs::metadata(&canonical_peer),
            ) {
                if tm.dev() == pm.dev() && tm.ino() == pm.ino() {
                    return Err(StoreError::Validation(
                        "peer database must not be the same file as target database".to_string(),
                    ));
                }
            }
        }
    }
    Ok(canonical_peer)
}

async fn validate_peer_schema_on_connection(conn: &mut SqliteConnection) -> StoreResult<()> {
    let legacy_exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM peer.sqlite_master \
         WHERE type = 'table' AND name = '_legacy_v1_conversation_sessions' LIMIT 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    if legacy_exists.is_some() {
        return Err(StoreError::Validation(
            "peer database has an unfinished pre-#492 migration; run `aiwc doctor` on a copy first"
                .to_string(),
        ));
    }

    for table in REQUIRED_THREE_TIER_TABLES {
        let exists: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM peer.sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
        )
        .bind(table)
        .fetch_optional(&mut *conn)
        .await
        .map_err(StoreError::external)?;
        if exists.is_none() {
            return Err(StoreError::Validation(format!(
                "peer database is missing 3-tier table '{table}'; upgrade peer database to the #492 schema first"
            )));
        }
    }

    let rows = sqlx::query("PRAGMA peer.table_info('conversation_sessions')")
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let has_blob_session_id = rows.iter().any(|row| {
        let name: String = row.try_get("name").unwrap_or_default();
        let col_type: String = row.try_get("type").unwrap_or_default();
        name == "session_id" && col_type.eq_ignore_ascii_case("BLOB")
    });
    if !has_blob_session_id {
        return Err(StoreError::Validation(
            "peer database conversation_sessions.session_id must be BLOB (#492 schema)".to_string(),
        ));
    }

    for kind in [ConversationRecordKind::Session, ConversationRecordKind::Web] {
        let tables = ThreeTierTables::for_kind(kind);
        let conflict_sql = format!(
            "SELECT 1 FROM peer.{s} p \
             JOIN main.{s} m ON m.source_id = p.source_id AND m.external_id = p.external_id \
             WHERE m.session_id != p.session_id LIMIT 1",
            s = tables.sessions
        );
        let has_conflict: Option<i64> = sqlx::query_scalar(AssertSqlSafe(conflict_sql))
            .fetch_optional(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        if has_conflict.is_some() {
            return Err(StoreError::Validation(format!(
                "peer database contains (source_id, external_id) in {} mapped to a different session_id",
                tables.sessions
            )));
        }
    }

    Ok(())
}

fn turn_digest_subquery(schema: &str, turns_table: &str, alias: &str) -> String {
    format!(
        "COALESCE((SELECT group_concat(\
            turn_index || ':' || hex(content_hash) || ':' || imported_at \
            || ':' || COALESCE(title, '') || ':' || COALESCE(parent_turn_idx, -1) \
            || ':' || COALESCE(prompt_kind, '') || ':' || COALESCE(prompt_tag, '') \
            || ':' || COALESCE(turn_kind, '') || ':' || COALESCE(agent_role, ''), \
            '|' ORDER BY turn_index ASC\
         ) FROM {schema}.{turns_table} WHERE session_id = {alias}.session_id), '')"
    )
}

fn skill_invocations_digest_subquery(schema: &str, alias: &str) -> String {
    format!(
        "((SELECT COUNT(*) FROM {schema}.conversation_skill_invocations WHERE session_id = {alias}.session_id), \
          COALESCE((SELECT group_concat(\
            turn_index || ':' || occurrence_index || ':' || COALESCE(char_start, -1) || ':' || COALESCE(char_end, -1) \
            || ':' || skill_slug || ':' || syntax_kind \
            || ':' || COALESCE(raw_token, '') || ':' || COALESCE(raw_skill_path, ''), \
            '|' ORDER BY turn_index ASC, occurrence_index ASC\
          ) FROM {schema}.conversation_skill_invocations WHERE session_id = {alias}.session_id), ''))"
    )
}

fn session_action_case_sql(tables: ThreeTierTables, peer_has_skill_invocations: bool) -> String {
    let meta_cmp = |p: &str, m: &str| -> (String, String) {
        if tables.is_web {
            (
                format!(
                    "({p}.qa_chars, {p}.detail_chars, COALESCE({p}.source_fingerprint, ''), \
                      {p}.title, {p}.missing, COALESCE({p}.started_at, ''), {p}.created_at, \
                      {p}.latest_prompt_preview, COALESCE({p}.source_locator, ''), \
                      {p}.source_id, {p}.adapter_id, {p}.external_id, {p}.id_hash_tail)"
                ),
                format!(
                    "({m}.qa_chars, {m}.detail_chars, COALESCE({m}.source_fingerprint, ''), \
                      {m}.title, {m}.missing, COALESCE({m}.started_at, ''), {m}.created_at, \
                      {m}.latest_prompt_preview, COALESCE({m}.source_locator, ''), \
                      {m}.source_id, {m}.adapter_id, {m}.external_id, {m}.id_hash_tail)"
                ),
            )
        } else {
            (
                format!(
                    "({p}.qa_chars, {p}.detail_chars, COALESCE({p}.source_fingerprint, ''), \
                      {p}.title, {p}.missing, COALESCE({p}.started_at, ''), {p}.created_at, \
                      {p}.latest_prompt_preview, COALESCE({p}.project_path, ''), \
                      COALESCE({p}.last_cwd, ''), COALESCE({p}.source_locator, ''), \
                      {p}.execution_origin, COALESCE({p}.execution_purpose, ''), \
                      {p}.user_visible, COALESCE({p}.parent_session_id, X''), \
                      {p}.source_id, {p}.adapter_id, {p}.external_id, {p}.id_hash_tail)"
                ),
                format!(
                    "({m}.qa_chars, {m}.detail_chars, COALESCE({m}.source_fingerprint, ''), \
                      {m}.title, {m}.missing, COALESCE({m}.started_at, ''), {m}.created_at, \
                      {m}.latest_prompt_preview, COALESCE({m}.project_path, ''), \
                      COALESCE({m}.last_cwd, ''), COALESCE({m}.source_locator, ''), \
                      {m}.execution_origin, COALESCE({m}.execution_purpose, ''), \
                      {m}.user_visible, COALESCE({m}.parent_session_id, X''), \
                      {m}.source_id, {m}.adapter_id, {m}.external_id, {m}.id_hash_tail)"
                ),
            )
        }
    };
    let (p_meta, m_meta) = meta_cmp("p", "m");
    let p_turns = turn_digest_subquery("peer", tables.turns, "p");
    let m_turns = turn_digest_subquery("main", tables.turns, "m");
    let inv_tiebreak = if !tables.is_web && peer_has_skill_invocations {
        let p_inv = skill_invocations_digest_subquery("peer", "p");
        let m_inv = skill_invocations_digest_subquery("main", "m");
        format!(" WHEN {p_inv} > {m_inv} THEN 'replace'")
    } else {
        String::new()
    };
    format!(
        "CASE \
            WHEN m.session_id IS NULL THEN 'insert' \
            WHEN (p.turn_count, COALESCE(p.updated_at, ''), p.imported_at) > \
                 (m.turn_count, COALESCE(m.updated_at, ''), m.imported_at) THEN 'replace' \
            WHEN (p.turn_count, COALESCE(p.updated_at, ''), p.imported_at) < \
                 (m.turn_count, COALESCE(m.updated_at, ''), m.imported_at) THEN 'keep' \
            WHEN {p_meta} > {m_meta} THEN 'replace' \
            WHEN {p_meta} < {m_meta} THEN 'keep' \
            WHEN {p_turns} > {m_turns} THEN 'replace' \
            WHEN {p_turns} < {m_turns} THEN 'keep'{inv_tiebreak} \
            ELSE 'keep' \
         END"
    )
}

async fn count_translation_actions_tx(
    conn: &mut sqlx::SqliteConnection,
    tables: ThreeTierTables,
    include_peer_sessions: bool,
) -> StoreResult<(usize, usize, usize)> {
    let existence_filter = if include_peer_sessions {
        format!(
            "(EXISTS (SELECT 1 FROM main.{s} ms WHERE ms.session_id = pt.session_id) \
              OR EXISTS (SELECT 1 FROM peer.{s} ps WHERE ps.session_id = pt.session_id))",
            s = tables.sessions
        )
    } else {
        format!(
            "EXISTS (SELECT 1 FROM main.{s} ms WHERE ms.session_id = pt.session_id)",
            s = tables.sessions
        )
    };
    let sql = format!(
        "SELECT \
            COALESCE(SUM(CASE WHEN mt.session_id IS NULL THEN 1 ELSE 0 END), 0), \
            COALESCE(SUM(CASE WHEN mt.session_id IS NOT NULL AND (\
                pt.updated_at > mt.updated_at \
                OR (pt.updated_at = mt.updated_at AND pt.translated_text > mt.translated_text)\
            ) THEN 1 ELSE 0 END), 0), \
            COALESCE(SUM(CASE WHEN mt.session_id IS NOT NULL AND NOT (\
                pt.updated_at > mt.updated_at \
                OR (pt.updated_at = mt.updated_at AND pt.translated_text > mt.translated_text)\
            ) THEN 1 ELSE 0 END), 0) \
         FROM peer.{tr} pt \
         LEFT JOIN main.{tr} mt \
           ON mt.session_id = pt.session_id AND mt.content_hash = pt.content_hash \
         WHERE {existence_filter}",
        tr = tables.translations
    );
    let (ins, upd, kept): (i64, i64, i64) = sqlx::query_as(AssertSqlSafe(sql))
        .fetch_one(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok((
        usize::try_from(ins).unwrap_or(0),
        usize::try_from(upd).unwrap_or(0),
        usize::try_from(kept).unwrap_or(0),
    ))
}

async fn count_peer_rows_for_sessions_tx(
    conn: &mut sqlx::SqliteConnection,
    table: &str,
    session_ids: &[Vec<u8>],
    covers_all_peer_sessions: bool,
) -> StoreResult<usize> {
    if session_ids.is_empty() {
        return Ok(0);
    }
    if covers_all_peer_sessions {
        let count: i64 =
            sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM peer.{table}")))
                .fetch_one(&mut *conn)
                .await
                .map_err(StoreError::external)?;
        return Ok(usize::try_from(count).unwrap_or(0));
    }
    let mut total = 0usize;
    for chunk in session_ids.chunks(500) {
        let placeholders = std::iter::repeat_n("?", chunk.len())
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("SELECT COUNT(*) FROM peer.{table} WHERE session_id IN ({placeholders})");
        let mut query = sqlx::query_scalar::<_, i64>(AssertSqlSafe(sql));
        for sid in chunk {
            query = query.bind(sid);
        }
        let count = query
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        total += usize::try_from(count).unwrap_or(0);
    }
    Ok(total)
}

async fn preview_family_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
) -> StoreResult<ConversationMergeFamilyCounts> {
    let tables = ThreeTierTables::for_kind(kind);
    let peer_has_invocations =
        !tables.is_web && peer_has_table(conn, "conversation_skill_invocations").await?;
    let case_sql = session_action_case_sql(tables, peer_has_invocations);
    // Avoid an unindexed CTE joined against hundreds of thousands of `part_index` rows;
    // SQLite evaluates the diff once and we only count child tables for changed sessions.
    let plan_sql = format!(
        "SELECT p.session_id, {case_sql} AS action \
         FROM peer.{s} p \
         LEFT JOIN main.{s} m ON m.session_id = p.session_id",
        s = tables.sessions,
    );
    let rows = sqlx::query(AssertSqlSafe(plan_sql))
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    let peer_sessions = rows.len();
    let mut inserted = 0usize;
    let mut replaced = 0usize;
    let mut kept = 0usize;
    let mut changed_session_ids = Vec::new();
    for row in rows {
        let action: String = row.try_get("action").map_err(StoreError::external)?;
        match action.as_str() {
            "insert" => {
                inserted += 1;
                let sid: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
                changed_session_ids.push(sid);
            }
            "replace" => {
                replaced += 1;
                let sid: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
                changed_session_ids.push(sid);
            }
            _ => kept += 1,
        }
    }

    let covers_all = changed_session_ids.len() == peer_sessions;
    let turns_written =
        count_peer_rows_for_sessions_tx(conn, tables.turns, &changed_session_ids, covers_all)
            .await?;
    let part_index_written =
        count_peer_rows_for_sessions_tx(conn, tables.part_index, &changed_session_ids, covers_all)
            .await?;
    let (translations_inserted, translations_updated, translations_kept) =
        count_translation_actions_tx(conn, tables, true).await?;

    Ok(ConversationMergeFamilyCounts {
        peer_sessions,
        sessions_inserted: inserted,
        sessions_replaced: replaced,
        sessions_kept: kept,
        turns_written,
        part_index_written,
        translations_inserted,
        translations_updated,
        translations_kept,
    })
}

async fn peer_has_table(conn: &mut sqlx::SqliteConnection, table_name: &str) -> StoreResult<bool> {
    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM peer.sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
    )
    .bind(table_name)
    .fetch_optional(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    Ok(exists.is_some())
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

async fn upsert_sessions_pass_tx(
    conn: &mut sqlx::SqliteConnection,
    tables: ThreeTierTables,
    plan: &str,
) -> StoreResult<()> {
    if tables.is_web {
        sqlx::query(AssertSqlSafe(format!(
            "INSERT INTO main.web_record_sessions (\
                session_id, id_hash_tail, source_id, adapter_id, external_id, title, \
                started_at, updated_at, source_locator, source_fingerprint, missing, \
                created_at, imported_at, turn_count, qa_chars, detail_chars, latest_prompt_preview\
             ) \
             SELECT \
                p.session_id, p.id_hash_tail, p.source_id, p.adapter_id, p.external_id, p.title, \
                p.started_at, p.updated_at, p.source_locator, p.source_fingerprint, p.missing, \
                p.created_at, p.imported_at, p.turn_count, p.qa_chars, p.detail_chars, p.latest_prompt_preview \
             FROM peer.web_record_sessions p \
             JOIN temp.{plan} pl ON pl.session_id = p.session_id \
             WHERE pl.action IN ('insert', 'replace') \
             ON CONFLICT(session_id) DO UPDATE SET \
                id_hash_tail = excluded.id_hash_tail, \
                source_id = excluded.source_id, \
                adapter_id = excluded.adapter_id, \
                external_id = excluded.external_id, \
                title = excluded.title, \
                started_at = excluded.started_at, \
                updated_at = excluded.updated_at, \
                source_locator = excluded.source_locator, \
                source_fingerprint = excluded.source_fingerprint, \
                missing = excluded.missing, \
                created_at = excluded.created_at, \
                imported_at = excluded.imported_at, \
                turn_count = excluded.turn_count, \
                qa_chars = excluded.qa_chars, \
                detail_chars = excluded.detail_chars, \
                latest_prompt_preview = excluded.latest_prompt_preview"
        )))
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
        return Ok(());
    }

    // Pass 1: upsert with parent_session_id = NULL so child rows sorting before parents never trip FK.
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO main.conversation_sessions (\
            session_id, id_hash_tail, parent_session_id, source_id, adapter_id, external_id, \
            title, project_path, started_at, updated_at, source_locator, source_fingerprint, \
            missing, created_at, imported_at, execution_origin, execution_purpose, \
            user_visible, last_cwd, turn_count, qa_chars, detail_chars, latest_prompt_preview\
         ) \
         SELECT \
            p.session_id, p.id_hash_tail, NULL, p.source_id, p.adapter_id, p.external_id, \
            p.title, p.project_path, p.started_at, p.updated_at, p.source_locator, p.source_fingerprint, \
            p.missing, p.created_at, p.imported_at, p.execution_origin, p.execution_purpose, \
            p.user_visible, p.last_cwd, p.turn_count, p.qa_chars, p.detail_chars, p.latest_prompt_preview \
         FROM peer.conversation_sessions p \
         JOIN temp.{plan} pl ON pl.session_id = p.session_id \
         WHERE pl.action IN ('insert', 'replace') \
         ON CONFLICT(session_id) DO UPDATE SET \
            id_hash_tail = excluded.id_hash_tail, \
            parent_session_id = NULL, \
            source_id = excluded.source_id, \
            adapter_id = excluded.adapter_id, \
            external_id = excluded.external_id, \
            title = excluded.title, \
            project_path = excluded.project_path, \
            started_at = excluded.started_at, \
            updated_at = excluded.updated_at, \
            source_locator = excluded.source_locator, \
            source_fingerprint = excluded.source_fingerprint, \
            missing = excluded.missing, \
            created_at = excluded.created_at, \
            imported_at = excluded.imported_at, \
            execution_origin = excluded.execution_origin, \
            execution_purpose = excluded.execution_purpose, \
            user_visible = excluded.user_visible, \
            last_cwd = excluded.last_cwd, \
            turn_count = excluded.turn_count, \
            qa_chars = excluded.qa_chars, \
            detail_chars = excluded.detail_chars, \
            latest_prompt_preview = excluded.latest_prompt_preview"
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    // Pass 2: link parent_session_id once every parent session row is present in main.
    sqlx::query(AssertSqlSafe(format!(
        "UPDATE main.conversation_sessions \
         SET parent_session_id = (\
            SELECT p.parent_session_id \
            FROM peer.conversation_sessions p \
            WHERE p.session_id = main.conversation_sessions.session_id \
              AND p.parent_session_id IS NOT NULL \
              AND EXISTS (\
                  SELECT 1 FROM main.conversation_sessions parent \
                  WHERE parent.session_id = p.parent_session_id\
              )\
         ) \
         WHERE session_id IN (\
            SELECT session_id FROM temp.{plan} WHERE action IN ('insert', 'replace')\
         )"
    )))
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    Ok(())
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
