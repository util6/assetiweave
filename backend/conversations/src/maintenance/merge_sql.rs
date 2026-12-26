//! SQL construction, peer schema validation, and read-only preview helpers for
//! cross-device `ATTACH DATABASE` merging (`merge_repo.rs`).

use std::path::{Path, PathBuf};

use sqlx::{AssertSqlSafe, Row, SqliteConnection};

use super::merge_repo::ConversationMergeFamilyCounts;
use crate::model::ConversationRecordKind;
use crate::storage::three_tier::ThreeTierTables;
use asset_core::db::{StoreError, StoreResult};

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

pub(super) fn plan_table_name(kind: ConversationRecordKind) -> &'static str {
    match kind {
        ConversationRecordKind::Session => "_merge_plan_conv",
        ConversationRecordKind::Web => "_merge_plan_web",
    }
}

pub(super) fn validate_peer_db_path(
    target_db_path: &Path,
    peer_db_path: &Path,
) -> StoreResult<PathBuf> {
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

pub(super) async fn validate_peer_schema_on_connection(
    conn: &mut SqliteConnection,
) -> StoreResult<()> {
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

pub(super) fn turn_digest_subquery(schema: &str, turns_table: &str, alias: &str) -> String {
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

pub(super) fn skill_invocations_digest_subquery(schema: &str, alias: &str) -> String {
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

pub(super) fn session_action_case_sql(
    tables: ThreeTierTables,
    peer_has_skill_invocations: bool,
) -> String {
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

pub(super) async fn count_translation_actions_tx(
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

pub(super) async fn count_peer_rows_for_sessions_tx(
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

pub(super) async fn preview_family_tx(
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

pub(super) async fn peer_has_table(
    conn: &mut sqlx::SqliteConnection,
    table_name: &str,
) -> StoreResult<bool> {
    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM peer.sqlite_master WHERE type = 'table' AND name = ?1 LIMIT 1",
    )
    .bind(table_name)
    .fetch_optional(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    Ok(exists.is_some())
}

pub(super) async fn upsert_sessions_pass_tx(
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
