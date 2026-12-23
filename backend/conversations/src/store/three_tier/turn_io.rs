//! 3-tier turn read primitives: L1 zero-cold-doc outline loading,
//! single-turn doc decompression, and single-card resolution (#492).

use std::collections::{BTreeMap, HashMap};

use sqlx::{AssertSqlSafe, Row, SqlitePool};

use super::ThreeTierTables;
use crate::domain::id::{
    derive_part_id, derive_part_id_key, derive_turn_id, derive_turn_id_key,
    format_canonical_session_id, parse_canonical_session_id_parts, SessionIdBytes, SessionIdTail,
};
use crate::domain::triad::{merge_turn_triad, TriadPart};
use crate::domain::turn_doc::{
    decode_turn_doc, decode_turn_qa, StoredTurnPart, TurnDocV1, TurnQaV1,
};
use crate::domain::{
    ConversationBlockDetail, ConversationBlockLocator, ConversationCardKindDefinition,
    ConversationCardRenderer, ConversationPart, ConversationPartKind, ConversationPartRole,
    ConversationRecordKind, ConversationSession, ConversationTurn, ConversationTurnDetail,
};
use crate::pricing::usage::TurnUsage;
use crate::store::conversation_repo::build_turn_details_from_groups;
use crate::translation::translations::{
    hydrate_parts_with_translations, load_session_translations_map_sqlx,
};
use asset_core::db::codec::decode_json;
use asset_core::db::{StoreError, StoreResult};

/// Lightweight L1 outline turn payload read strictly from hot `*_turns` + warm `*_turn_qa`.
#[derive(Debug, Clone)]
pub struct SessionOutlineQaTurn {
    pub turn_index: i64,
    pub canonical_turn_id: String,
    pub title: Option<String>,
    pub prompt: String,
    pub response: Option<String>,
    pub started_at: String,
    pub detail_chars: usize,
    pub cards_count: usize,
    pub answer_part_idx: Option<i64>,
}

pub fn build_session_canonical_id(
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
    tail: &SessionIdTail,
) -> String {
    format_canonical_session_id(kind, session_id, tail)
}

pub fn decode_turn_qa_row(row: &sqlx::sqlite::SqliteRow) -> StoreResult<TurnQaV1> {
    let codec: i64 = row.try_get("codec").map_err(StoreError::external)?;
    let blob: Vec<u8> = row.try_get("qa_blob").map_err(StoreError::external)?;
    decode_turn_qa(codec, &blob).map_err(StoreError::external)
}

pub fn decode_turn_doc_row(row: &sqlx::sqlite::SqliteRow) -> StoreResult<TurnDocV1> {
    let codec: i64 = row.try_get("codec").map_err(StoreError::external)?;
    let blob: Vec<u8> = row.try_get("doc_blob").map_err(StoreError::external)?;
    decode_turn_doc(codec, &blob).map_err(StoreError::external)
}

pub async fn resolve_session_row_by_canonical_id(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    canonical_session_id: &str,
) -> StoreResult<Option<(SessionIdBytes, SessionIdTail, ConversationSession)>> {
    let Some((head, tail)) = parse_canonical_session_id_parts(canonical_session_id) else {
        return Ok(None);
    };
    let tables = ThreeTierTables::for_kind(kind);
    let sql = if tables.is_web {
        format!(
            "SELECT session_id, id_hash_tail, source_id, adapter_id, external_id, title, \
                    NULL AS project_path, started_at, updated_at, source_locator, source_fingerprint, \
                    missing, created_at, imported_at, 'user' AS execution_origin, \
                    NULL AS execution_purpose, 1 AS user_visible, NULL AS last_cwd \
             FROM {} WHERE session_id = ?1",
            tables.sessions
        )
    } else {
        format!(
            "SELECT session_id, id_hash_tail, source_id, adapter_id, external_id, title, \
                    project_path, started_at, updated_at, source_locator, source_fingerprint, \
                    missing, created_at, imported_at, execution_origin, execution_purpose, \
                    user_visible, last_cwd \
             FROM {} WHERE session_id = ?1",
            tables.sessions
        )
    };
    let Some(row) = sqlx::query(AssertSqlSafe(sql))
        .bind(head.as_slice())
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
    else {
        return Ok(None);
    };
    let stored_tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
    let Ok(stored_tail) = SessionIdTail::try_from(stored_tail_vec.as_slice()) else {
        return Ok(None);
    };
    if stored_tail != tail {
        return Ok(None);
    }
    let session = map_session_row(kind, &row, &head, &stored_tail)?;
    Ok(Some((head, stored_tail, session)))
}

pub(crate) fn map_session_row(
    kind: ConversationRecordKind,
    row: &sqlx::sqlite::SqliteRow,
    head: &SessionIdBytes,
    tail: &SessionIdTail,
) -> StoreResult<ConversationSession> {
    Ok(ConversationSession {
        id: build_session_canonical_id(kind, head, tail),
        source_id: row.try_get("source_id").map_err(StoreError::external)?,
        adapter_id: row.try_get("adapter_id").map_err(StoreError::external)?,
        external_id: row.try_get("external_id").map_err(StoreError::external)?,
        title: row.try_get("title").map_err(StoreError::external)?,
        project_path: row.try_get("project_path").map_err(StoreError::external)?,
        started_at: row.try_get("started_at").map_err(StoreError::external)?,
        updated_at: row.try_get("updated_at").map_err(StoreError::external)?,
        source_locator: row
            .try_get("source_locator")
            .map_err(StoreError::external)?,
        source_fingerprint: row
            .try_get("source_fingerprint")
            .map_err(StoreError::external)?,
        missing: row
            .try_get::<i64, _>("missing")
            .map_err(StoreError::external)?
            != 0,
        created_at: row.try_get("created_at").map_err(StoreError::external)?,
        imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
        execution_origin: row
            .try_get::<Option<String>, _>("execution_origin")
            .map_err(StoreError::external)?
            .unwrap_or_else(|| "user".to_string()),
        execution_purpose: row
            .try_get("execution_purpose")
            .map_err(StoreError::external)?,
        user_visible: row
            .try_get::<Option<i64>, _>("user_visible")
            .map_err(StoreError::external)?
            .map(|v| v != 0)
            .unwrap_or(true),
        last_cwd: row.try_get("last_cwd").map_err(StoreError::external)?,
    })
}

/// Resolves a canonical turn ID via `idx_*_turns_id_key` to `(session_id_bytes, canonical_session_id, turn_index)`.
pub async fn resolve_turn_id_by_key_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    canonical_turn_id: &str,
) -> StoreResult<Option<(SessionIdBytes, String, i64)>> {
    let Some(id_key) = derive_turn_id_key(canonical_turn_id) else {
        return Ok(None);
    };
    let tables = ThreeTierTables::for_kind(kind);
    let sql = format!(
        "SELECT t.session_id, s.id_hash_tail, t.turn_index \
         FROM {turns} t \
         JOIN {sessions} s ON s.session_id = t.session_id \
         WHERE t.id_key = ?1 \
         LIMIT 16",
        turns = tables.turns,
        sessions = tables.sessions
    );
    let rows = sqlx::query(AssertSqlSafe(sql))
        .bind(id_key.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(sid), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let canonical_sid = build_session_canonical_id(kind, &sid, &tail);
        let derived_tid = derive_turn_id(tables.turn_id_prefix, &canonical_sid, turn_index);
        if derived_tid == canonical_turn_id {
            return Ok(Some((sid, canonical_sid, turn_index)));
        }
    }
    Ok(None)
}

/// L1 outline loader: reads ONLY hot `*_sessions` + `*_turns` + warm `*_turn_qa`.
/// ZERO reads from cold `*_turn_docs` (#492).
pub async fn load_session_outline_qa_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    canonical_session_id: &str,
) -> StoreResult<(ConversationSession, Vec<SessionOutlineQaTurn>)> {
    let (sid, _tail, session) =
        resolve_session_row_by_canonical_id(pool, kind, canonical_session_id)
            .await?
            .ok_or_else(|| {
                StoreError::NotFound(format!("session not found: {canonical_session_id}"))
            })?;
    let tables = ThreeTierTables::for_kind(kind);
    let sql = format!(
        "SELECT t.turn_index, t.title, t.started_at, t.detail_chars, t.cards_count, \
                t.answer_part_idx, q.codec, q.qa_blob \
         FROM {turns} t \
         JOIN {qa} q ON q.session_id = t.session_id AND q.turn_index = t.turn_index \
         WHERE t.session_id = ?1 \
         ORDER BY t.turn_index ASC",
        turns = tables.turns,
        qa = tables.qa,
    );
    let rows = sqlx::query(AssertSqlSafe(sql))
        .bind(sid.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut turns = Vec::with_capacity(rows.len());
    for row in rows {
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let qa = decode_turn_qa_row(&row)?;
        turns.push(SessionOutlineQaTurn {
            turn_index,
            canonical_turn_id: derive_turn_id(tables.turn_id_prefix, &session.id, turn_index),
            title: row.try_get("title").map_err(StoreError::external)?,
            prompt: qa.p,
            response: qa.r,
            started_at: row.try_get("started_at").map_err(StoreError::external)?,
            detail_chars: row
                .try_get::<i64, _>("detail_chars")
                .map_err(StoreError::external)?
                .max(0) as usize,
            cards_count: row
                .try_get::<i64, _>("cards_count")
                .map_err(StoreError::external)?
                .max(0) as usize,
            answer_part_idx: row
                .try_get("answer_part_idx")
                .map_err(StoreError::external)?,
        });
    }
    Ok((session, turns))
}

async fn load_adapter_context(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
) -> StoreResult<(String, Vec<ConversationCardKindDefinition>)> {
    let tables = ThreeTierTables::for_kind(kind);
    let adapter_id: String = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT adapter_id FROM {} WHERE session_id = ?1",
        tables.sessions
    )))
    .bind(session_id.as_slice())
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)?;
    let card_kinds_json = sqlx::query_scalar::<_, String>(
        "SELECT card_kinds_json FROM conversation_adapters WHERE id = ?1",
    )
    .bind(&adapter_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?
    .unwrap_or_else(|| "[]".to_string());
    Ok((adapter_id, decode_json(card_kinds_json)?))
}

fn assemble_turn_from_parts(
    tables: ThreeTierTables,
    adapter_id: &str,
    canonical_session_id: &str,
    row: &sqlx::sqlite::SqliteRow,
    qa: TurnQaV1,
    doc: TurnDocV1,
    translations: &HashMap<[u8; 32], String>,
) -> StoreResult<(ConversationTurn, Vec<ConversationPart>)> {
    let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
    let canonical_turn_id = derive_turn_id(tables.turn_id_prefix, canonical_session_id, turn_index);
    let parent_turn_idx: Option<i64> = row
        .try_get("parent_turn_idx")
        .map_err(StoreError::external)?;
    let parent_turn_id =
        parent_turn_idx.map(|idx| derive_turn_id(tables.turn_id_prefix, canonical_session_id, idx));
    let process_json = doc
        .process
        .as_ref()
        .filter(|p| !p.is_empty())
        .and_then(|p| serde_json::to_string(p).ok());
    let triad_parts: Vec<TriadPart> = doc
        .parts
        .iter()
        .map(StoredTurnPart::to_triad_part)
        .collect();
    let mut restored = merge_turn_triad(
        adapter_id,
        tables.part_id_prefix,
        &canonical_turn_id,
        &qa.p,
        doc.process.as_ref(),
        qa.r.as_deref(),
        &triad_parts,
    );
    hydrate_parts_with_translations(&mut restored, translations);
    let usage_json: Option<String> = if tables.has_usage {
        row.try_get("usage_json").map_err(StoreError::external)?
    } else {
        None
    };
    let turn = ConversationTurn {
        id: canonical_turn_id,
        session_id: canonical_session_id.to_string(),
        turn_index,
        prompt: qa.p,
        title: row.try_get("title").map_err(StoreError::external)?,
        started_at: row.try_get("started_at").map_err(StoreError::external)?,
        ended_at: row.try_get("ended_at").map_err(StoreError::external)?,
        imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
        model: row.try_get("model").map_err(StoreError::external)?,
        process: process_json,
        response: qa.r,
        turn_kind: row.try_get("turn_kind").map_err(StoreError::external)?,
        agent_role: row.try_get("agent_role").map_err(StoreError::external)?,
        parent_turn_id,
        usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
        prompt_kind: row.try_get("prompt_kind").map_err(StoreError::external)?,
        prompt_tag: row.try_get("prompt_tag").map_err(StoreError::external)?,
    };
    Ok((turn, restored))
}

/// Loads and decompresses ALL turns for one session (4 PK-range queries).
pub async fn load_session_turns_hydrated_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
    canonical_session_id: &str,
) -> StoreResult<Vec<ConversationTurnDetail>> {
    let tables = ThreeTierTables::for_kind(kind);
    let (adapter_id, card_kinds) = load_adapter_context(pool, kind, session_id).await?;
    let usage_col = if tables.has_usage {
        "usage_json"
    } else {
        "NULL AS usage_json"
    };
    let turn_sql = format!(
        "SELECT turn_index, parent_turn_idx, prompt_kind, prompt_tag, turn_kind, agent_role, \
                title, started_at, ended_at, imported_at, model, {usage_col} \
         FROM {} WHERE session_id = ?1 ORDER BY turn_index ASC",
        tables.turns
    );
    let turn_rows = sqlx::query(AssertSqlSafe(turn_sql))
        .bind(session_id.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    if turn_rows.is_empty() {
        return Ok(Vec::new());
    }

    let qa_sql = format!(
        "SELECT turn_index, codec, qa_blob FROM {} WHERE session_id = ?1",
        tables.qa
    );
    let qa_rows = sqlx::query(AssertSqlSafe(qa_sql))
        .bind(session_id.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut qa_by_idx = HashMap::with_capacity(qa_rows.len());
    for r in qa_rows {
        let idx: i64 = r.try_get("turn_index").map_err(StoreError::external)?;
        qa_by_idx.insert(idx, decode_turn_qa_row(&r)?);
    }

    let doc_sql = format!(
        "SELECT turn_index, codec, doc_blob FROM {} WHERE session_id = ?1",
        tables.docs
    );
    let doc_rows = sqlx::query(AssertSqlSafe(doc_sql))
        .bind(session_id.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut doc_by_idx = HashMap::with_capacity(doc_rows.len());
    for r in doc_rows {
        let idx: i64 = r.try_get("turn_index").map_err(StoreError::external)?;
        doc_by_idx.insert(idx, decode_turn_doc_row(&r)?);
    }

    let translations = load_session_translations_map_sqlx(pool, kind, session_id).await?;
    let mut turns = Vec::with_capacity(turn_rows.len());
    let mut parts_by_turn = BTreeMap::new();
    for row in &turn_rows {
        let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let qa = qa_by_idx.remove(&idx).unwrap_or_default();
        let doc = doc_by_idx.remove(&idx).unwrap_or_default();
        let (turn, parts) = assemble_turn_from_parts(
            tables,
            &adapter_id,
            canonical_session_id,
            row,
            qa,
            doc,
            &translations,
        )?;
        parts_by_turn.insert(turn.id.clone(), parts);
        turns.push(turn);
    }
    let groups = crate::domain::fold_legacy_pseudo_turns(turns);
    build_turn_details_from_groups(groups, parts_by_turn, &adapter_id, &card_kinds)
}

/// Decompresses ONLY `(session_id, turn_index)` (falls back to full session load
/// only if hot `turn_kind` reveals legacy pseudo-turns requiring folding).
pub async fn load_single_turn_detail_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
    canonical_session_id: &str,
    turn_index: i64,
) -> StoreResult<ConversationTurnDetail> {
    let tables = ThreeTierTables::for_kind(kind);
    let has_pseudo: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM {} WHERE session_id = ?1 \
         AND turn_kind IN ('subagent','agent','continuation','main_continuation'))",
        tables.turns
    )))
    .bind(session_id.as_slice())
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)?;
    if has_pseudo != 0 {
        let details =
            load_session_turns_hydrated_sqlx(pool, kind, session_id, canonical_session_id).await?;
        let target_id = derive_turn_id(tables.turn_id_prefix, canonical_session_id, turn_index);
        return details
            .into_iter()
            .find(|d| d.turn.id == target_id || d.turn.turn_index == turn_index)
            .ok_or_else(|| StoreError::NotFound(format!("turn not found: {target_id}")));
    }

    let (adapter_id, card_kinds) = load_adapter_context(pool, kind, session_id).await?;
    let usage_col = if tables.has_usage {
        "usage_json"
    } else {
        "NULL AS usage_json"
    };
    let turn_sql = format!(
        "SELECT turn_index, parent_turn_idx, prompt_kind, prompt_tag, turn_kind, agent_role, \
                title, started_at, ended_at, imported_at, model, {usage_col} \
         FROM {} WHERE session_id = ?1 AND turn_index = ?2",
        tables.turns
    );
    let row = sqlx::query(AssertSqlSafe(turn_sql))
        .bind(session_id.as_slice())
        .bind(turn_index)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
        .ok_or_else(|| {
            StoreError::NotFound(format!(
                "turn {turn_index} not found in {canonical_session_id}"
            ))
        })?;
    let qa_sql = format!(
        "SELECT codec, qa_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
        tables.qa
    );
    let qa = match sqlx::query(AssertSqlSafe(qa_sql))
        .bind(session_id.as_slice())
        .bind(turn_index)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
    {
        Some(r) => decode_turn_qa_row(&r)?,
        None => TurnQaV1::default(),
    };
    let doc_sql = format!(
        "SELECT codec, doc_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
        tables.docs
    );
    let doc = match sqlx::query(AssertSqlSafe(doc_sql))
        .bind(session_id.as_slice())
        .bind(turn_index)
        .fetch_optional(pool)
        .await
        .map_err(StoreError::external)?
    {
        Some(r) => decode_turn_doc_row(&r)?,
        None => TurnDocV1::default(),
    };
    let translations = load_session_translations_map_sqlx(pool, kind, session_id).await?;
    let (turn, parts) = assemble_turn_from_parts(
        tables,
        &adapter_id,
        canonical_session_id,
        &row,
        qa,
        doc,
        &translations,
    )?;
    let mut parts_by_turn = BTreeMap::new();
    parts_by_turn.insert(turn.id.clone(), parts);
    let groups = crate::domain::fold_legacy_pseudo_turns(vec![turn]);
    build_turn_details_from_groups(groups, parts_by_turn, &adapter_id, &card_kinds)?
        .into_iter()
        .next()
        .ok_or_else(|| StoreError::NotFound("turn detail assembly returned empty".to_string()))
}

/// Resolves a single card/part via `*_part_index` and decompresses ONLY its owning
/// turn (warm QA if answer card, cold doc otherwise).
pub async fn load_single_card_detail_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    resolved_part_id: &str,
    block_id: &str,
) -> StoreResult<Option<ConversationBlockDetail>> {
    let Some(id_key) = derive_part_id_key(resolved_part_id) else {
        return Ok(None);
    };
    let tables = ThreeTierTables::for_kind(kind);
    let sql = format!(
        "SELECT pi.session_id, s.id_hash_tail, s.adapter_id, pi.turn_index, pi.part_index, \
                t.answer_part_idx \
         FROM {pi} pi \
         JOIN {sessions} s ON s.session_id = pi.session_id \
         JOIN {turns} t ON t.session_id = pi.session_id AND t.turn_index = pi.turn_index \
         WHERE pi.id_key = ?1 \
         LIMIT 16",
        pi = tables.part_index,
        sessions = tables.sessions,
        turns = tables.turns,
    );
    let rows = sqlx::query(AssertSqlSafe(sql))
        .bind(id_key.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;

    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(sid), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let part_index: i64 = row.try_get("part_index").map_err(StoreError::external)?;
        let answer_part_idx: Option<i64> = row
            .try_get("answer_part_idx")
            .map_err(StoreError::external)?;
        let canonical_sid = build_session_canonical_id(kind, &sid, &tail);
        let canonical_tid = derive_turn_id(tables.turn_id_prefix, &canonical_sid, turn_index);
        let derived_pid = derive_part_id(tables.part_id_prefix, &canonical_tid, part_index);
        if derived_pid != resolved_part_id {
            continue;
        }
        let (adapter_id, card_kinds) = load_adapter_context(pool, kind, &sid).await?;
        let translations = load_session_translations_map_sqlx(pool, kind, &sid).await?;

        let part = if answer_part_idx == Some(part_index) {
            let qa_sql = format!(
                "SELECT codec, qa_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
                tables.qa
            );
            let Some(qa_row) = sqlx::query(AssertSqlSafe(qa_sql))
                .bind(sid.as_slice())
                .bind(turn_index)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
            else {
                continue;
            };
            let qa = decode_turn_qa_row(&qa_row)?;
            let resp = qa.r.unwrap_or_default();
            let card_kind = if tables.is_web {
                format!("{adapter_id}.answer")
            } else {
                "answer".to_string()
            };
            let mut part = ConversationPart {
                id: derived_pid,
                turn_id: canonical_tid,
                part_index,
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some(resp),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: Some(crate::domain::ConversationContentCardDescriptor {
                    schema_version: 1,
                    kind: card_kind,
                    renderer: None,
                    semantic_role: None,
                }),
                metadata_json: None,
                translated_text: None,
                signal: None,
                tool_name: None,
                file_path: None,
            };
            hydrate_parts_with_translations(std::slice::from_mut(&mut part), &translations);
            part
        } else {
            let doc_sql = format!(
                "SELECT codec, doc_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
                tables.docs
            );
            let Some(doc_row) = sqlx::query(AssertSqlSafe(doc_sql))
                .bind(sid.as_slice())
                .bind(turn_index)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?
            else {
                continue;
            };
            let doc = decode_turn_doc_row(&doc_row)?;
            let triad_parts: Vec<TriadPart> = doc
                .parts
                .iter()
                .map(StoredTurnPart::to_triad_part)
                .collect();
            let mut restored = merge_turn_triad(
                &adapter_id,
                tables.part_id_prefix,
                &canonical_tid,
                "",
                doc.process.as_ref(),
                None,
                &triad_parts,
            );
            hydrate_parts_with_translations(&mut restored, &translations);
            let Some(found) = restored.into_iter().find(|p| p.part_index == part_index) else {
                continue;
            };
            found
        };

        let cards = crate::domain::projection::project_conversation_content_cards(
            &part,
            &adapter_id,
            &card_kinds,
        )
        .map_err(|err| StoreError::Validation(err.to_string()))?;
        if let Some(card) = cards
            .iter()
            .find(|c| c.node_id == block_id || c.node_id == resolved_part_id)
            .or_else(|| cards.first())
        {
            let mut locator =
                crate::store::conversation_repo::projection::conversation_card_block_locator(
                    kind,
                    &canonical_sid,
                    &part,
                    card,
                );
            if block_id == part.id
                || resolved_part_id == part.id
                || asset_core::contracts::id_fragment::conversation_id_fragment(&part.id)
                    == block_id
            {
                locator.block_id = block_id.to_string();
            }
            return Ok(Some(ConversationBlockDetail {
                locator,
                content: card.body.clone(),
                translated_content: card.translated_body.clone(),
            }));
        }
        let content = part
            .text
            .clone()
            .or_else(|| part.command.clone())
            .unwrap_or_default();
        return Ok(Some(ConversationBlockDetail {
            locator: ConversationBlockLocator {
                record_kind: if tables.is_web { "web" } else { "session" }.to_string(),
                session_id: canonical_sid,
                turn_id: part.turn_id,
                block_id: block_id.to_string(),
                part_id: Some(part.id),
                kind: part.kind.as_str().to_string(),
                label: part.command_label,
                semantic_role: None,
                renderer: ConversationCardRenderer::Plain,
                role: part.role,
                content_length: content.chars().count(),
                language: part.language,
                cwd: part.cwd,
                status: part.status,
                exit_code: part.exit_code,
            },
            content,
            translated_content: part.translated_text,
        }));
    }
    Ok(None)
}

/// Resolves the prompt text stored in `conversation_turn_qa` for a canonical turn ID.
pub async fn resolve_turn_prompt_sqlx(pool: &SqlitePool, conversation_turn_id: &str) -> String {
    let Ok(Some((sid_bytes, _, turn_index))) =
        resolve_turn_id_by_key_sqlx(pool, ConversationRecordKind::Session, conversation_turn_id)
            .await
    else {
        return String::new();
    };
    let Ok(Some(row)) = sqlx::query(
        "SELECT codec, qa_blob FROM conversation_turn_qa WHERE session_id = ?1 AND turn_index = ?2",
    )
    .bind(sid_bytes.as_slice())
    .bind(turn_index)
    .fetch_optional(pool)
    .await
    else {
        return String::new();
    };
    decode_turn_qa_row(&row).map(|qa| qa.p).unwrap_or_default()
}

#[cfg(test)]
#[path = "turn_io_tests.rs"]
mod tests;
