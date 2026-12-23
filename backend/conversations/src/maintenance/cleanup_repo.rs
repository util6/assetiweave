//! 对话历史安全清理的存储原语（#305, #492）。

use std::collections::{BTreeSet, HashMap};

use sqlx::{FromRow, Row, Sqlite, SqlitePool};

use crate::model::id::{
    format_canonical_session_id, parse_canonical_session_id_parts, SessionIdBytes, SessionIdTail,
};
use crate::model::ConversationRecordKind;
use crate::storage::conversation_repo::*;
use crate::storage::three_tier::decode_turn_qa_row;
use asset_core::db::{StoreError, StoreResult};
use chrono::Utc;

/// 一次人工清理的墓碑记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCleanupTombstone {
    pub session_id: String,
    pub source_id: String,
    pub external_id: String,
    pub category: Option<String>,
    pub reason: Option<String>,
    pub cleaned_at: String,
}

pub async fn upsert_conversation_cleanup_tombstone_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    tombstone: &ConversationCleanupTombstone,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO conversation_cleanup_tombstones (
            source_id, external_id, session_id, category, reason, cleaned_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        ON CONFLICT(source_id, external_id) DO UPDATE SET
            session_id = excluded.session_id,
            category = excluded.category,
            reason = excluded.reason,
            cleaned_at = excluded.cleaned_at
        "#,
    )
    .bind(&tombstone.source_id)
    .bind(&tombstone.external_id)
    .bind(&tombstone.session_id)
    .bind(&tombstone.category)
    .bind(&tombstone.reason)
    .bind(&tombstone.cleaned_at)
    .execute(conn)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ConversationCleanupCandidateFilter<'a> {
    pub source_id: Option<&'a str>,
    pub include_missing: bool,
    pub include_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCleanupCandidateRow {
    pub session_id: String,
    pub short_id: String,
    pub external_id: String,
    pub title: String,
    pub source_id: String,
    pub adapter_id: String,
    pub missing: bool,
    pub execution_origin: String,
    pub user_visible: bool,
    pub first_prompt: Option<String>,
    pub turn_count: i64,
    pub estimated_bytes: i64,
    pub updated_at: Option<String>,
    pub imported_at: String,
}

#[derive(Debug, FromRow)]
struct ConversationCleanupCandidateRowSqlx {
    session_id: Vec<u8>,
    id_hash_tail: Vec<u8>,
    external_id: String,
    title: String,
    source_id: String,
    adapter_id: String,
    missing: i64,
    execution_origin: String,
    user_visible: i64,
    turn_count: i64,
    estimated_bytes: i64,
    updated_at: Option<String>,
    imported_at: String,
}

/// 一次性取出「正常会话 + `missing` 僵尸会话」的候选行。
///
/// `estimated_bytes` 使用未压缩字符总量 `s.qa_chars + s.detail_chars`（而非压缩
/// BLOB 字节数），保持 `low_value_max_bytes = 4096` 安全护栏语义不变 (#492)。
pub async fn list_conversation_cleanup_candidates_sqlx(
    pool: &SqlitePool,
    filter: ConversationCleanupCandidateFilter<'_>,
) -> StoreResult<Vec<ConversationCleanupCandidateRow>> {
    let rows = sqlx::query_as::<_, ConversationCleanupCandidateRowSqlx>(
        r#"
        SELECT s.session_id, s.id_hash_tail, s.external_id, s.title, s.source_id,
               s.adapter_id, s.missing, s.execution_origin, s.user_visible,
               s.updated_at, s.imported_at, s.turn_count,
               (s.qa_chars + s.detail_chars) AS estimated_bytes
        FROM conversation_sessions s
        WHERE (?1 IS NULL OR s.source_id = ?1)
          AND (?2 = 1 OR s.missing = 0)
          AND (?3 = 1 OR s.user_visible = 1)
        ORDER BY s.source_id ASC, s.session_id ASC
        "#,
    )
    .bind(filter.source_id)
    .bind(i64::from(filter.include_missing))
    .bind(i64::from(filter.include_hidden))
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    let session_bytes: Vec<SessionIdBytes> = rows
        .iter()
        .filter_map(|r| SessionIdBytes::try_from(r.session_id.as_slice()).ok())
        .collect();
    let mut first_prompts: HashMap<SessionIdBytes, String> = HashMap::new();
    for chunk in session_bytes.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT session_id, codec, qa_blob FROM conversation_turn_qa \
             WHERE turn_index = 0 AND session_id IN (",
        );
        let mut sep = qb.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        for qa_row in qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?
        {
            let sid_vec: Vec<u8> = qa_row.try_get("session_id").map_err(StoreError::external)?;
            if let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) {
                if let Ok(qa) = decode_turn_qa_row(&qa_row) {
                    first_prompts.insert(head, qa.p);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(row.session_id.as_slice()),
            SessionIdTail::try_from(row.id_hash_tail.as_slice()),
        ) else {
            continue;
        };
        let canonical_id =
            format_canonical_session_id(ConversationRecordKind::Session, &head, &tail);
        let first_prompt = first_prompts.remove(&head);
        out.push(ConversationCleanupCandidateRow {
            short_id: crate::model::conversation_id_fragment(&canonical_id),
            session_id: canonical_id,
            external_id: row.external_id,
            title: row.title,
            source_id: row.source_id,
            adapter_id: row.adapter_id,
            missing: row.missing == 1,
            execution_origin: row.execution_origin,
            user_visible: row.user_visible != 0,
            first_prompt,
            turn_count: row.turn_count,
            estimated_bytes: row.estimated_bytes,
            updated_at: row.updated_at,
            imported_at: row.imported_at,
        });
    }
    Ok(out)
}

#[allow(dead_code)]
pub async fn conversation_cleanup_tombstone_exists_sqlx(
    pool: &SqlitePool,
    source_id: &str,
    external_id: &str,
) -> StoreResult<bool> {
    sqlx::query_scalar(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM conversation_cleanup_tombstones
            WHERE source_id = ?1 AND external_id = ?2
        )
        "#,
    )
    .bind(source_id)
    .bind(external_id)
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)
}

pub(crate) async fn conversation_cleanup_tombstone_exists_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
    external_id: &str,
) -> StoreResult<bool> {
    sqlx::query_scalar(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM conversation_cleanup_tombstones
            WHERE source_id = ?1 AND external_id = ?2
        )
        "#,
    )
    .bind(source_id)
    .bind(external_id)
    .fetch_one(&mut *conn)
    .await
    .map_err(StoreError::external)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConversationCleanupDeleteCounts {
    pub sessions: usize,
    pub subagent_sessions: usize,
    pub turns: usize,
    pub parts: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationCleanupDeleteResult {
    pub deleted: ConversationCleanupDeleteCounts,
    pub tombstoned: Vec<ConversationCleanupTombstone>,
    pub not_found_session_ids: Vec<String>,
    pub search_source_revision: i64,
    pub search_index_health: Option<String>,
}

pub async fn delete_conversation_sessions_cascade_sqlx(
    pool: &SqlitePool,
    session_ids: &[String],
    category: Option<&str>,
    reason: Option<&str>,
) -> StoreResult<ConversationCleanupDeleteResult> {
    if session_ids.is_empty() {
        return Ok(ConversationCleanupDeleteResult::default());
    }
    let mut tx = begin_immediate_with_retry(pool, 8).await?;
    let result =
        delete_conversation_sessions_cascade_sqlx_tx(&mut tx, session_ids, category, reason)
            .await?;
    if result.deleted.sessions > 0 {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Conversations,
        )
        .await
        .map_err(StoreError::external)?;
    }
    tx.commit().await.map_err(StoreError::external)?;
    Ok(result)
}

pub async fn delete_conversation_sessions_cascade_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    session_ids: &[String],
    category: Option<&str>,
    reason: Option<&str>,
) -> StoreResult<ConversationCleanupDeleteResult> {
    if session_ids.is_empty() {
        return Ok(ConversationCleanupDeleteResult::default());
    }
    let cleaned_at = Utc::now().to_rfc3339();
    let mut req_bytes: Vec<SessionIdBytes> = Vec::new();
    let mut req_by_bytes: HashMap<SessionIdBytes, String> = HashMap::new();
    for raw in session_ids {
        if let Some((head, _)) = parse_canonical_session_id_parts(raw) {
            if let std::collections::hash_map::Entry::Vacant(e) = req_by_bytes.entry(head) {
                e.insert(raw.clone());
                req_bytes.push(head);
            }
        }
    }

    let mut root_rows: Vec<(String, String, String, SessionIdBytes)> = Vec::new();
    if !req_bytes.is_empty() {
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT session_id, id_hash_tail, source_id, external_id \
             FROM conversation_sessions WHERE session_id IN (",
        );
        let mut sep = qb.separated(", ");
        for head in &req_bytes {
            sep.push_bind(head.as_slice());
        }
        sep.push_unseparated(") ORDER BY session_id ASC");
        for row in qb
            .build()
            .fetch_all(&mut *conn)
            .await
            .map_err(StoreError::external)?
        {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
            let (Ok(head), Ok(tail)) = (
                SessionIdBytes::try_from(sid_vec.as_slice()),
                SessionIdTail::try_from(tail_vec.as_slice()),
            ) else {
                continue;
            };
            let canonical =
                format_canonical_session_id(ConversationRecordKind::Session, &head, &tail);
            let source_id: String = row.try_get("source_id").map_err(StoreError::external)?;
            let external_id: String = row.try_get("external_id").map_err(StoreError::external)?;
            root_rows.push((canonical, source_id, external_id, head));
        }
    }

    let found_root_ids: BTreeSet<String> = root_rows.iter().map(|row| row.0.clone()).collect();
    let not_found_session_ids: Vec<String> = session_ids
        .iter()
        .filter(|id| !found_root_ids.contains(*id))
        .cloned()
        .collect();

    if root_rows.is_empty() {
        return Ok(ConversationCleanupDeleteResult {
            not_found_session_ids,
            ..Default::default()
        });
    }

    // Recursive closure over the indexed `parent_session_id BLOB(16)` column.
    let mut tree_qb = sqlx::QueryBuilder::<Sqlite>::new("WITH RECURSIVE tree(sid) AS (");
    for (idx, (_, _, _, head)) in root_rows.iter().enumerate() {
        if idx > 0 {
            tree_qb.push(" UNION ");
        }
        tree_qb.push("SELECT ").push_bind(head.to_vec());
    }
    tree_qb.push(
        " UNION SELECT s.session_id FROM conversation_sessions s \
          JOIN tree ON s.parent_session_id = tree.sid) \
          SELECT DISTINCT t.sid FROM tree t \
          JOIN conversation_sessions s ON s.session_id = t.sid",
    );
    let tree_rows = tree_qb
        .build()
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let tree_bytes: Vec<SessionIdBytes> = tree_rows
        .into_iter()
        .filter_map(|r| {
            let v: Vec<u8> = r.try_get("sid").ok()?;
            SessionIdBytes::try_from(v.as_slice()).ok()
        })
        .collect();

    let mut turns_deleted = 0u64;
    let mut parts_deleted = 0u64;
    for chunk in tree_bytes.chunks(200) {
        let mut t_cnt = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT COUNT(*) FROM conversation_turns WHERE session_id IN (",
        );
        let mut sep = t_cnt.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        let c: i64 = t_cnt
            .build_query_scalar()
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        turns_deleted += c.max(0) as u64;

        let mut p_cnt = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT COUNT(*) FROM conversation_part_index WHERE session_id IN (",
        );
        let mut sep = p_cnt.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        let pc: i64 = p_cnt
            .build_query_scalar()
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        parts_deleted += pc.max(0) as u64;
    }

    // `ON DELETE CASCADE` removes `*_turns`, `*_turn_qa`, `*_turn_docs`, `*_part_index`, and `*_translations`.
    let mut sessions_deleted = 0u64;
    for chunk in tree_bytes.chunks(200) {
        let mut del = sqlx::QueryBuilder::<Sqlite>::new(
            "DELETE FROM conversation_sessions WHERE session_id IN (",
        );
        let mut sep = del.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        sessions_deleted += del
            .build()
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?
            .rows_affected();
    }

    let search_source_revision =
        crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(conn).await?;
    let search_index_health = sqlx::query_scalar::<_, String>(
        "SELECT health FROM conversation_search_index_state WHERE id = 1",
    )
    .fetch_optional(&mut *conn)
    .await
    .map_err(StoreError::external)?;

    let mut tombstoned = Vec::with_capacity(root_rows.len());
    for (session_id, source_id, external_id, _) in root_rows {
        let tombstone = ConversationCleanupTombstone {
            session_id,
            source_id,
            external_id,
            category: category.map(str::to_string),
            reason: reason.map(str::to_string),
            cleaned_at: cleaned_at.clone(),
        };
        upsert_conversation_cleanup_tombstone_sqlx_tx(conn, &tombstone).await?;
        tombstoned.push(tombstone);
    }

    let sessions = usize::try_from(sessions_deleted)
        .map_err(|_| StoreError::external("invalid deleted session count"))?;
    Ok(ConversationCleanupDeleteResult {
        deleted: ConversationCleanupDeleteCounts {
            sessions,
            subagent_sessions: sessions.saturating_sub(found_root_ids.len()),
            turns: usize::try_from(turns_deleted)
                .map_err(|_| StoreError::external("invalid deleted turn count"))?,
            parts: usize::try_from(parts_deleted)
                .map_err(|_| StoreError::external("invalid deleted part count"))?,
        },
        tombstoned,
        not_found_session_ids,
        search_source_revision,
        search_index_health,
    })
}

#[cfg(test)]
#[path = "cleanup_repo_tests.rs"]
mod tests;
