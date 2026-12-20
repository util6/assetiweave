use std::collections::{BTreeSet, HashMap};

use sqlx::{AssertSqlSafe, Row, Sqlite, SqlitePool};

use crate::backend::domain::conversations::id::{
    derive_turn_id, format_canonical_session_id, parse_canonical_session_id_parts, SessionIdBytes,
    SessionIdTail,
};
use crate::backend::domain::conversations::search_corpus::current_search_corpus_policy;
use crate::backend::domain::conversations::triad::{merge_turn_triad, TriadPart};
use crate::backend::domain::conversations::turn_doc::{StoredTurnPart, TurnDocV1, TurnQaV1};
use crate::backend::domain::ConversationRecordKind;
use crate::backend::store::conversations::three_tier::{
    decode_turn_doc_row, decode_turn_qa_row, ThreeTierTables,
};
use crate::backend::store::{StoreError, StoreResult};

#[derive(Debug, Clone)]
pub struct ConversationSearchIndexDocumentRow {
    pub document_kind: String,
    pub record_kind: String,
    pub session_id: String,
    pub turn_id: String,
    pub part_id: String,
    pub block_id: String,
    pub card_kind: String,
    pub semantic_role: String,
    pub prompt_title: String,
    /// 会话标题；Prompt/Card 文档留空，由 Session 文档承载。
    pub session_title: String,
    pub content: String,
    pub adapter_id: String,
    pub source_id: String,
    pub project_path: String,
    /// 子代理会话的可见父会话 ID；根会话为空。
    pub parent_session_id: String,
}

#[derive(Debug, Clone)]
struct SearchIndexSessionRow {
    sid_bytes: SessionIdBytes,
    session_id: String,
    title: String,
    adapter_id: String,
    source_id: String,
    project_path: String,
    parent_session_id: String,
}

/// 整库装载（受控整代重建使用）。
pub async fn load_conversation_search_index_documents_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<ConversationSearchIndexDocumentRow>> {
    load_conversation_search_index_documents_inner(pool, None).await
}

/// 轻量枚举全部可索引会话 ID（`conversation_sessions` 与 `web_record_sessions`），
/// 供 50 会话分批流式重建使用（#490）。
pub async fn load_all_conversation_search_session_ids_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<String>> {
    let mut ids = Vec::new();
    for kind in [ConversationRecordKind::Session, ConversationRecordKind::Web] {
        let tables = ThreeTierTables::for_kind(kind);
        let rows = sqlx::query(AssertSqlSafe(format!(
            "SELECT session_id, id_hash_tail FROM {} ORDER BY session_id ASC",
            tables.sessions
        )))
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
        for row in rows {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
            if let (Ok(head), Ok(tail)) = (
                SessionIdBytes::try_from(sid_vec.as_slice()),
                SessionIdTail::try_from(tail_vec.as_slice()),
            ) {
                ids.push(format_canonical_session_id(kind, &head, &tail));
            }
        }
    }
    Ok(ids)
}

/// 只装载指定会话的文档（事实提交后的增量推进使用）。
pub async fn load_conversation_search_index_documents_for_sessions_sqlx(
    pool: &SqlitePool,
    session_ids: &[String],
) -> StoreResult<Vec<ConversationSearchIndexDocumentRow>> {
    load_conversation_search_index_documents_inner(pool, Some(session_ids)).await
}

async fn load_conversation_search_index_documents_inner(
    pool: &SqlitePool,
    session_ids: Option<&[String]>,
) -> StoreResult<Vec<ConversationSearchIndexDocumentRow>> {
    let filter_bytes: Option<Vec<SessionIdBytes>> = session_ids.map(|list| {
        list.iter()
            .filter_map(|id| parse_canonical_session_id_parts(id).map(|(h, _)| h))
            .collect()
    });
    if matches!(filter_bytes.as_deref(), Some([])) {
        return Ok(Vec::new());
    }

    let mut documents = Vec::new();
    for kind in [ConversationRecordKind::Session, ConversationRecordKind::Web] {
        let tables = ThreeTierTables::for_kind(kind);
        let record_kind_label = if tables.is_web { "web" } else { "session" };
        let session_rows = load_sessions_sqlx(pool, kind, filter_bytes.as_deref()).await?;
        if session_rows.is_empty() {
            continue;
        }
        let bin_ids: Vec<SessionIdBytes> = session_rows.iter().map(|s| s.sid_bytes).collect();
        let (mut qa_map, mut doc_map, mut turn_indices_by_sid) =
            load_turns_qa_docs_sqlx(pool, tables, &bin_ids).await?;

        for session in session_rows {
            let Some(mut indices) = turn_indices_by_sid.remove(&session.sid_bytes) else {
                continue;
            };
            indices.sort_unstable();
            let mut session_documents = Vec::new();
            let mut first_prompt = String::new();
            for turn_index in indices {
                let qa: TurnQaV1 = qa_map
                    .remove(&(session.sid_bytes, turn_index))
                    .unwrap_or_default();
                let doc: TurnDocV1 = doc_map
                    .remove(&(session.sid_bytes, turn_index))
                    .unwrap_or_default();
                if first_prompt.is_empty() {
                    first_prompt = qa.p.clone();
                }
                let turn_id =
                    derive_turn_id(tables.turn_id_prefix, &session.session_id, turn_index);
                let prompt_title = search_prompt_title(None, &qa.p);
                let triad_parts: Vec<TriadPart> = doc
                    .parts
                    .iter()
                    .map(StoredTurnPart::to_triad_part)
                    .collect();
                let restored_parts = merge_turn_triad(
                    &session.adapter_id,
                    tables.part_id_prefix,
                    &turn_id,
                    &qa.p,
                    doc.process.as_ref(),
                    qa.r.as_deref(),
                    &triad_parts,
                );
                let corpus_documents = current_search_corpus_policy().extract(
                    &crate::backend::domain::conversations::search_corpus::CorpusTurnFacts {
                        turn_id: &turn_id,
                        prompt: &qa.p,
                        response: qa.r.as_deref(),
                        parts: &restored_parts,
                    },
                );

                for document in corpus_documents {
                    let (document_kind, card_kind, semantic_role) =
                        corpus_signal_scoping(document.signal);
                    let block_id = prompt_block_id(&turn_id, document.signal, &document);
                    session_documents.push(ConversationSearchIndexDocumentRow {
                        document_kind,
                        record_kind: record_kind_label.to_string(),
                        session_id: session.session_id.clone(),
                        turn_id: turn_id.clone(),
                        part_id: String::new(),
                        block_id,
                        card_kind,
                        semantic_role,
                        prompt_title: prompt_title.clone(),
                        session_title: String::new(),
                        content: document.text,
                        adapter_id: session.adapter_id.clone(),
                        source_id: session.source_id.clone(),
                        project_path: session.project_path.clone(),
                        parent_session_id: session.parent_session_id.clone(),
                    });
                }
            }

            let title = if session.title.trim().is_empty() {
                search_prompt_title(None, &first_prompt)
            } else {
                session.title.clone()
            };
            documents.push(session_document_row(
                &session,
                record_kind_label,
                &title,
                &session_documents,
            ));
            documents.extend(session_documents);
        }
    }
    Ok(documents)
}

fn session_document_row(
    session: &SearchIndexSessionRow,
    record_kind: &str,
    title: &str,
    session_documents: &[ConversationSearchIndexDocumentRow],
) -> ConversationSearchIndexDocumentRow {
    let mut aggregate = String::new();
    for document in session_documents {
        if document.content.is_empty() {
            continue;
        }
        if !aggregate.is_empty() {
            aggregate.push('\n');
        }
        aggregate.push_str(&document.content);
        if aggregate.len() >= MAX_SESSION_DOCUMENT_BYTES {
            break;
        }
    }
    truncate_on_char_boundary(&mut aggregate, MAX_SESSION_DOCUMENT_BYTES);
    ConversationSearchIndexDocumentRow {
        document_kind: "session".to_string(),
        record_kind: record_kind.to_string(),
        session_id: session.session_id.clone(),
        turn_id: String::new(),
        part_id: String::new(),
        block_id: format!("{}:session", session.session_id),
        card_kind: String::new(),
        semantic_role: "session".to_string(),
        prompt_title: String::new(),
        session_title: title.to_string(),
        content: aggregate,
        adapter_id: session.adapter_id.clone(),
        source_id: session.source_id.clone(),
        project_path: session.project_path.clone(),
        parent_session_id: session.parent_session_id.clone(),
    }
}

const MAX_SESSION_DOCUMENT_BYTES: usize = 512 * 1024;

fn truncate_on_char_boundary(text: &mut String, max_bytes: usize) {
    if text.len() <= max_bytes {
        return;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

async fn load_sessions_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    filter_bytes: Option<&[SessionIdBytes]>,
) -> StoreResult<Vec<SearchIndexSessionRow>> {
    let tables = ThreeTierTables::for_kind(kind);
    let mut qb = if tables.is_web {
        sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT s.session_id, s.id_hash_tail, s.title, s.adapter_id, s.source_id, \
                    '' AS project_path, NULL AS parent_sid, NULL AS parent_tail \
             FROM web_record_sessions s WHERE s.missing = 0 ",
        )
    } else {
        sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT s.session_id, s.id_hash_tail, s.title, s.adapter_id, s.source_id, \
                    COALESCE(s.project_path, '') AS project_path, \
                    p.session_id AS parent_sid, p.id_hash_tail AS parent_tail \
             FROM conversation_sessions s \
             LEFT JOIN conversation_sessions p \
               ON s.execution_origin = 'subagent' AND p.session_id = s.parent_session_id \
             WHERE s.missing = 0 ",
        )
    };
    if let Some(ids) = filter_bytes {
        qb.push("AND s.session_id IN (");
        let mut sep = qb.separated(", ");
        for sid in ids {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(") ");
    }
    qb.push("ORDER BY s.session_id ASC");
    let rows = qb
        .build()
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let parent_sid: Option<Vec<u8>> =
            row.try_get("parent_sid").map_err(StoreError::external)?;
        let parent_tail: Option<Vec<u8>> =
            row.try_get("parent_tail").map_err(StoreError::external)?;
        let parent_session_id = match (parent_sid, parent_tail) {
            (Some(ps), Some(pt)) => match (
                SessionIdBytes::try_from(ps.as_slice()),
                SessionIdTail::try_from(pt.as_slice()),
            ) {
                (Ok(ph), Ok(ptail)) => format_canonical_session_id(kind, &ph, &ptail),
                _ => String::new(),
            },
            _ => String::new(),
        };
        out.push(SearchIndexSessionRow {
            sid_bytes: head,
            session_id: format_canonical_session_id(kind, &head, &tail),
            title: row.try_get("title").map_err(StoreError::external)?,
            adapter_id: row.try_get("adapter_id").map_err(StoreError::external)?,
            source_id: row.try_get("source_id").map_err(StoreError::external)?,
            project_path: row.try_get("project_path").map_err(StoreError::external)?,
            parent_session_id,
        });
    }
    Ok(out)
}

async fn load_turns_qa_docs_sqlx(
    pool: &SqlitePool,
    tables: ThreeTierTables,
    session_ids: &[SessionIdBytes],
) -> StoreResult<(
    HashMap<(SessionIdBytes, i64), TurnQaV1>,
    HashMap<(SessionIdBytes, i64), TurnDocV1>,
    HashMap<SessionIdBytes, Vec<i64>>,
)> {
    let mut qa_map = HashMap::new();
    let mut doc_map = HashMap::new();
    let mut indices_by_sid: HashMap<SessionIdBytes, Vec<i64>> = HashMap::new();

    for chunk in session_ids.chunks(200) {
        let mut t_qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, turn_index FROM {} WHERE session_id IN (",
            tables.turns
        ));
        let mut sep = t_qb.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        for row in t_qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?
        {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            if let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) {
                let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
                indices_by_sid.entry(head).or_default().push(idx);
            }
        }

        let mut qa_qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, turn_index, codec, qa_blob FROM {} WHERE session_id IN (",
            tables.qa
        ));
        let mut sep = qa_qb.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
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

        let mut doc_qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, turn_index, codec, doc_blob FROM {} WHERE session_id IN (",
            tables.docs
        ));
        let mut sep = doc_qb.separated(", ");
        for sid in chunk {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(")");
        for row in doc_qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?
        {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            if let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) {
                let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
                doc_map.insert((head, idx), decode_turn_doc_row(&row)?);
            }
        }
    }

    Ok((qa_map, doc_map, indices_by_sid))
}

/// 索引不可用时的正确性回退：分批流式解压并按同一高信号语料做子串匹配（#492）。
/// 不可在压缩 BLOB 上直接用 SQL `instr()` 筛选，否则会漏命中 zstd 压缩轮次。
pub async fn search_session_ids_by_corpus_sqlx(
    pool: &SqlitePool,
    record_kind: ConversationRecordKind,
    needle: &str,
    aggregate_to_parent: bool,
) -> StoreResult<Vec<String>> {
    let needle = needle.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let tables = ThreeTierTables::for_kind(record_kind);
    let record_kind_label = if tables.is_web { "web" } else { "session" };
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT session_id, id_hash_tail FROM {} WHERE missing = 0 ORDER BY session_id ASC",
        tables.sessions
    )))
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    let mut all_ids = Vec::with_capacity(rows.len());
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        if let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) {
            all_ids.push(format_canonical_session_id(record_kind, &head, &tail));
        }
    }

    let mut matched = BTreeSet::new();
    for chunk in all_ids.chunks(50) {
        let documents =
            load_conversation_search_index_documents_for_sessions_sqlx(pool, chunk).await?;
        for document in documents {
            if document.record_kind == record_kind_label
                && document.content.to_lowercase().contains(&needle)
            {
                matched.insert(document.session_id);
            }
        }
    }
    if aggregate_to_parent && !matched.is_empty() && !tables.is_web {
        let child_bytes: Vec<SessionIdBytes> = matched
            .iter()
            .filter_map(|id| parse_canonical_session_id_parts(id).map(|(h, _)| h))
            .collect();
        for chunk in child_bytes.chunks(200) {
            let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
                "SELECT p.session_id, p.id_hash_tail \
                 FROM conversation_sessions c \
                 JOIN conversation_sessions p ON p.session_id = c.parent_session_id \
                 WHERE c.execution_origin = 'subagent' AND c.session_id IN (",
            );
            let mut sep = qb.separated(", ");
            for sid in chunk {
                sep.push_bind(sid.as_slice());
            }
            sep.push_unseparated(")");
            for row in qb
                .build()
                .fetch_all(pool)
                .await
                .map_err(StoreError::external)?
            {
                let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
                let tail_vec: Vec<u8> =
                    row.try_get("id_hash_tail").map_err(StoreError::external)?;
                if let (Ok(head), Ok(tail)) = (
                    SessionIdBytes::try_from(sid_vec.as_slice()),
                    SessionIdTail::try_from(tail_vec.as_slice()),
                ) {
                    matched.insert(format_canonical_session_id(
                        ConversationRecordKind::Session,
                        &head,
                        &tail,
                    ));
                }
            }
        }
    }
    Ok(matched.into_iter().collect())
}

fn corpus_signal_scoping(
    signal: crate::backend::domain::conversations::search_corpus::SearchCorpusSignal,
) -> (String, String, String) {
    use crate::backend::domain::conversations::search_corpus::SearchCorpusSignal;

    match signal {
        SearchCorpusSignal::Prompt => (
            SearchCorpusSignal::Prompt.as_str().to_string(),
            SearchCorpusSignal::Prompt.as_str().to_string(),
            String::new(),
        ),
        SearchCorpusSignal::Answer => (
            "card".to_string(),
            SearchCorpusSignal::Answer.as_str().to_string(),
            SearchCorpusSignal::Answer.as_str().to_string(),
        ),
        SearchCorpusSignal::ChangedFile => (
            "card".to_string(),
            SearchCorpusSignal::ChangedFile.as_str().to_string(),
            SearchCorpusSignal::ChangedFile.as_str().to_string(),
        ),
        SearchCorpusSignal::CommandLabel => (
            "card".to_string(),
            SearchCorpusSignal::CommandLabel.as_str().to_string(),
            SearchCorpusSignal::CommandLabel.as_str().to_string(),
        ),
    }
}

fn prompt_block_id(
    turn_id: &str,
    signal: crate::backend::domain::conversations::search_corpus::SearchCorpusSignal,
    document: &crate::backend::domain::conversations::search_corpus::SearchCorpusDocument,
) -> String {
    use crate::backend::domain::conversations::search_corpus::SearchCorpusSignal;

    match signal {
        SearchCorpusSignal::Prompt => format!("{turn_id}-prompt"),
        _ => document.anchor_id(),
    }
}

fn search_prompt_title(title: Option<String>, prompt_text: &str) -> String {
    title
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| {
            prompt_text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Untitled prompt")
                .trim()
                .to_string()
        })
}
