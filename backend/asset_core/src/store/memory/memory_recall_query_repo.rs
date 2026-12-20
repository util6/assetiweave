use std::collections::{BTreeSet, HashMap};

use sqlx::{sqlite::SqliteRow, AssertSqlSafe, Row, Sqlite, SqlitePool};

use crate::backend::domain::conversations::id::{
    derive_turn_id, format_canonical_session_id, parse_canonical_session_id_parts, SessionIdBytes,
    SessionIdTail,
};
use crate::backend::domain::{
    ConversationRecordKind, MemoryRecallTurnRef, MemoryRecordKind, MemoryScope,
};
use crate::backend::store::conversations::three_tier::{
    decode_turn_doc_row, decode_turn_qa_row, resolve_turn_id_by_key_sqlx, ThreeTierTables,
};
use crate::backend::store::{StoreError, StoreResult};

/// 召回单元（等价于轮次）的定位时间与顺序统一由热表列派生（零冷文档读取）。
#[allow(clippy::too_many_arguments)]
pub async fn list_memory_recall_turn_refs_sqlx(
    pool: &SqlitePool,
    scope: &MemoryScope,
    since: Option<&str>,
    until: Option<&str>,
    include_unavailable: bool,
    limit: usize,
    offset: usize,
) -> StoreResult<(usize, Vec<MemoryRecallTurnRef>)> {
    let scope_sid_bytes: Option<Vec<u8>> = match scope.session_id.as_deref() {
        Some(raw) => match parse_canonical_session_id_parts(raw) {
            Some((head, _)) => Some(head.to_vec()),
            None => return Ok((0, Vec::new())),
        },
        None => None,
    };

    let cte = r#"
      WITH recall_units AS (
        SELECT 'session' AS record_kind, s.source_id, s.session_id, s.id_hash_tail,
               s.title AS session_title, s.project_path, t.turn_index,
               COALESCE(
                   strftime('%Y-%m-%dT%H:%M:%SZ', NULLIF(trim(t.started_at), '')),
                   strftime('%Y-%m-%dT%H:%M:%SZ', t.imported_at)
               ) AS located_at
        FROM conversation_turns t
        JOIN conversation_sessions s ON s.session_id = t.session_id
        WHERE s.adapter_id <> 'assetiweave-memory-recall'
          AND s.user_visible = 1 AND s.execution_origin != 'internal_memory'
          AND (?1 IS NULL OR s.adapter_id = ?1)
          AND (?2 IS NULL OR s.source_id = ?2)
          AND (?3 IS NULL OR s.project_path = ?3)
          AND (?4 IS NULL OR s.session_id = ?4)
          AND (?5 = 1 OR s.missing = 0)
        UNION ALL
        SELECT 'web' AS record_kind, s.source_id, s.session_id, s.id_hash_tail,
               s.title AS session_title, NULL AS project_path, t.turn_index,
               COALESCE(
                   strftime('%Y-%m-%dT%H:%M:%SZ', NULLIF(trim(t.started_at), '')),
                   strftime('%Y-%m-%dT%H:%M:%SZ', t.imported_at)
               ) AS located_at
        FROM web_record_turns t
        JOIN web_record_sessions s ON s.session_id = t.session_id
        WHERE s.adapter_id <> 'assetiweave-memory-recall'
          AND (?1 IS NULL OR s.adapter_id = ?1)
          AND (?2 IS NULL OR s.source_id = ?2)
          AND ?3 IS NULL
          AND (?4 IS NULL OR s.session_id = ?4)
          AND (?5 = 1 OR s.missing = 0)
      )
    "#;
    let time_filter = r#"
      WHERE (?6 IS NULL OR located_at >= COALESCE(strftime('%Y-%m-%dT%H:%M:%SZ', ?6), ?6))
        AND (?7 IS NULL OR located_at <= COALESCE(strftime('%Y-%m-%dT%H:%M:%SZ', ?7), ?7))
    "#;

    let count_sql = format!("{cte} SELECT COUNT(*) FROM recall_units {time_filter}");
    let total_count: i64 = sqlx::query(AssertSqlSafe(count_sql))
        .bind(&scope.app_id)
        .bind(&scope.source_id)
        .bind(&scope.project_path)
        .bind(scope_sid_bytes.as_deref())
        .bind(i64::from(include_unavailable))
        .bind(since)
        .bind(until)
        .fetch_one(pool)
        .await?
        .try_get(0)?;

    let page_sql = format!(
        "{cte}
         SELECT record_kind, source_id, session_id, id_hash_tail, session_title, project_path, turn_index
         FROM recall_units {time_filter}
         ORDER BY located_at DESC, record_kind, session_id, turn_index
         LIMIT ?8 OFFSET ?9"
    );
    let rows = sqlx::query(AssertSqlSafe(page_sql))
        .bind(&scope.app_id)
        .bind(&scope.source_id)
        .bind(&scope.project_path)
        .bind(scope_sid_bytes.as_deref())
        .bind(i64::from(include_unavailable))
        .bind(since)
        .bind(until)
        .bind(
            i64::try_from(limit)
                .map_err(|_| StoreError::Validation("invalid Recall limit".to_string()))?,
        )
        .bind(
            i64::try_from(offset)
                .map_err(|_| StoreError::Validation("invalid Recall offset".to_string()))?,
        )
        .fetch_all(pool)
        .await?;
    let total = usize::try_from(total_count)
        .map_err(|_| StoreError::Validation("invalid Recall turn count".to_string()))?;
    let selected = rows
        .iter()
        .map(map_memory_recall_turn_ref)
        .collect::<StoreResult<Vec<_>>>()?;
    Ok((total, selected))
}

fn map_memory_recall_turn_ref(row: &SqliteRow) -> StoreResult<MemoryRecallTurnRef> {
    let kind_str: String = row.try_get("record_kind")?;
    let is_web = kind_str == "web";
    let conv_kind = if is_web {
        ConversationRecordKind::Web
    } else {
        ConversationRecordKind::Session
    };
    let tables = ThreeTierTables::for_kind(conv_kind);
    let sid_vec: Vec<u8> = row.try_get("session_id")?;
    let tail_vec: Vec<u8> = row.try_get("id_hash_tail")?;
    let head = SessionIdBytes::try_from(sid_vec.as_slice())
        .map_err(|_| StoreError::external("invalid recall session_id length"))?;
    let tail = SessionIdTail::try_from(tail_vec.as_slice())
        .map_err(|_| StoreError::external("invalid recall id_hash_tail length"))?;
    let turn_index: i64 = row.try_get("turn_index")?;
    let session_id = format_canonical_session_id(conv_kind, &head, &tail);
    let turn_id = derive_turn_id(tables.turn_id_prefix, &session_id, turn_index);
    Ok(MemoryRecallTurnRef {
        record_kind: if is_web {
            MemoryRecordKind::Web
        } else {
            MemoryRecordKind::Session
        },
        source_id: row.try_get("source_id")?,
        session_id,
        session_title: row.try_get("session_title")?,
        project_path: row.try_get("project_path")?,
        turn_id,
        turn_index,
    })
}

pub async fn filter_valid_recall_sessions_sqlx(
    pool: &SqlitePool,
    record_kind: MemoryRecordKind,
    session_ids: &[String],
) -> StoreResult<BTreeSet<String>> {
    let bin_ids: Vec<SessionIdBytes> = session_ids
        .iter()
        .filter_map(|id| parse_canonical_session_id_parts(id).map(|(h, _)| h))
        .collect();
    if bin_ids.is_empty() {
        return Ok(BTreeSet::new());
    }
    let (conv_kind, sessions_table, extra_filter) = match record_kind {
        MemoryRecordKind::Session => (
            ConversationRecordKind::Session,
            "conversation_sessions",
            "AND s.user_visible = 1 AND s.execution_origin != 'internal_memory'",
        ),
        MemoryRecordKind::Web => (ConversationRecordKind::Web, "web_record_sessions", ""),
    };
    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT s.session_id, s.id_hash_tail FROM {sessions_table} s \
         WHERE s.missing = 0 AND s.adapter_id <> 'assetiweave-memory-recall' \
           {extra_filter} AND s.session_id IN ("
    ));
    let mut sep = qb.separated(", ");
    for sid in &bin_ids {
        sep.push_bind(sid.as_slice());
    }
    sep.push_unseparated(")");
    let rows = qb
        .build()
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut out = BTreeSet::new();
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        if let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) {
            out.insert(format_canonical_session_id(conv_kind, &head, &tail));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RecallPartFacts {
    pub turn_id: String,
    pub kind: String,
    pub text: Option<String>,
    pub command: Option<String>,
    pub cwd: Option<String>,
    pub command_label: Option<String>,
    pub metadata_json: Option<String>,
    pub status: Option<String>,
    pub exit_code: Option<i64>,
    #[sqlx(default)]
    pub signal: Option<String>,
    #[sqlx(default)]
    pub tool_name: Option<String>,
    #[sqlx(default)]
    pub file_path: Option<String>,
}

pub async fn load_recall_parts_for_turns_sqlx(
    pool: &SqlitePool,
    record_kind: MemoryRecordKind,
    turn_ids: &[String],
) -> StoreResult<Vec<RecallPartFacts>> {
    if turn_ids.is_empty() {
        return Ok(Vec::new());
    }
    let conv_kind = match record_kind {
        MemoryRecordKind::Session => ConversationRecordKind::Session,
        MemoryRecordKind::Web => ConversationRecordKind::Web,
    };
    let tables = ThreeTierTables::for_kind(conv_kind);
    let unique_turn_ids: Vec<String> = turn_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut targets: Vec<(SessionIdBytes, i64, String)> = Vec::new();
    for tid in &unique_turn_ids {
        if let Some((sid, _, idx)) = resolve_turn_id_by_key_sqlx(pool, conv_kind, tid).await? {
            targets.push((sid, idx, tid.clone()));
        }
    }
    if targets.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for chunk in targets.chunks(100) {
        let mut turn_id_by_key: HashMap<(SessionIdBytes, i64), String> = HashMap::new();
        let mut qa_qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, turn_index, codec, qa_blob FROM {} WHERE ",
            tables.qa
        ));
        let mut sep = qa_qb.separated(" OR ");
        for (sid, idx, tid) in chunk {
            turn_id_by_key.insert((*sid, *idx), tid.clone());
            sep.push("(session_id = ")
                .push_bind_unseparated(sid.as_slice())
                .push_unseparated(" AND turn_index = ")
                .push_bind_unseparated(*idx)
                .push_unseparated(")");
        }
        let mut qa_map = HashMap::new();
        if matches!(record_kind, MemoryRecordKind::Web) {
            for row in qa_qb
                .build()
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
            {
                let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
                if let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) {
                    let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
                    qa_map.insert((head, idx), decode_turn_qa_row(&row)?);
                }
            }
        }

        let mut doc_qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, turn_index, codec, doc_blob FROM {} WHERE ",
            tables.docs
        ));
        let mut sep = doc_qb.separated(" OR ");
        for (sid, idx, _) in chunk {
            sep.push("(session_id = ")
                .push_bind_unseparated(sid.as_slice())
                .push_unseparated(" AND turn_index = ")
                .push_bind_unseparated(*idx)
                .push_unseparated(")");
        }
        for row in doc_qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?
        {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
                continue;
            };
            let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
            let Some(turn_id) = turn_id_by_key.get(&(head, idx)).cloned() else {
                continue;
            };
            let doc = decode_turn_doc_row(&row)?;
            match record_kind {
                MemoryRecordKind::Session => {
                    for part in doc.parts {
                        let attrs = part
                            .attrs_json
                            .as_deref()
                            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok());
                        let get_str = |k: &str| {
                            attrs
                                .as_ref()
                                .and_then(|v| v.get(k))
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                        };
                        let has_command = attrs
                            .as_ref()
                            .and_then(|v| v.get("has_command"))
                            .and_then(|v| v.as_i64())
                            != Some(0);
                        let (text, command) = if part.kind == "command" {
                            if has_command {
                                (get_str("summary"), part.content)
                            } else {
                                (get_str("summary").or(part.content), None)
                            }
                        } else {
                            (part.content, None)
                        };
                        let exit_code = attrs
                            .as_ref()
                            .and_then(|v| v.get("exit_code"))
                            .and_then(|v| v.as_i64());
                        out.push(RecallPartFacts {
                            turn_id: turn_id.clone(),
                            kind: part.kind,
                            text,
                            command,
                            cwd: get_str("cwd"),
                            command_label: get_str("command_label"),
                            metadata_json: None,
                            status: get_str("status"),
                            exit_code,
                            signal: get_str("signal"),
                            tool_name: get_str("tool_name"),
                            file_path: get_str("file_path"),
                        });
                    }
                    if let Some(proc_val) = doc.process {
                        for item in proc_val.items {
                            let is_command = item.kind == "command";
                            let (text, command) = if is_command {
                                (item.summary, item.content)
                            } else {
                                (item.content.or(item.summary), None)
                            };
                            out.push(RecallPartFacts {
                                turn_id: turn_id.clone(),
                                kind: item.kind,
                                text,
                                command,
                                cwd: item.cwd,
                                command_label: item.label,
                                metadata_json: None,
                                status: item.status,
                                exit_code: item.exit_code.map(i64::from),
                                signal: item.signal,
                                tool_name: None,
                                file_path: None,
                            });
                        }
                    }
                }
                MemoryRecordKind::Web => {
                    for part in doc.parts {
                        out.push(RecallPartFacts {
                            turn_id: turn_id.clone(),
                            kind: if part.kind == "answer" {
                                "text".to_string()
                            } else {
                                "tool".to_string()
                            },
                            text: part.content,
                            command: None,
                            cwd: None,
                            command_label: None,
                            metadata_json: None,
                            status: None,
                            exit_code: None,
                            signal: None,
                            tool_name: None,
                            file_path: None,
                        });
                    }
                }
            }
        }
        if matches!(record_kind, MemoryRecordKind::Web) {
            for ((head, idx), qa) in qa_map {
                if let (Some(turn_id), Some(resp)) = (turn_id_by_key.get(&(head, idx)), qa.r) {
                    if !resp.trim().is_empty() {
                        out.push(RecallPartFacts {
                            turn_id: turn_id.clone(),
                            kind: "text".to_string(),
                            text: Some(resp),
                            command: None,
                            cwd: None,
                            command_label: None,
                            metadata_json: None,
                            status: None,
                            exit_code: None,
                            signal: None,
                            tool_name: None,
                            file_path: None,
                        });
                    }
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "memory_recall_query_repo_tests.rs"]
mod tests;
