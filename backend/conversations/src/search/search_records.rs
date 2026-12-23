use std::collections::HashMap;

use sqlx::Row;

use crate::domain::id::{
    derive_turn_id, format_canonical_session_id, parse_canonical_session_id_parts,
    parse_session_id_prefix, SessionIdBytes, SessionIdTail,
};
use crate::domain::triad::{merge_turn_triad, TriadPart};
use crate::domain::turn_doc::{StoredTurnPart, TurnDocV1, TurnQaV1};
use crate::domain::{
    ConversationCardKindDefinition, ConversationPart, ConversationRecordKind,
    ConversationSearchCardType, ConversationSession, ConversationSessionListItem, ConversationTurn,
};
use crate::pricing::usage::TurnUsage;
use crate::store::conversation_repo::prefixes::{
    query_part_index_by_id_key, query_sessions_by_binary_lookup, query_turns_by_id_key,
};
use crate::store::conversation_repo::ConversationRecordTables;
use crate::store::three_tier::{decode_turn_doc_row, decode_turn_qa_row};
use crate::translation::translations::hydrate_parts_with_translations;
use crate::translation::translations::load_session_translations_map_sqlx;
use asset_core::db::{codec::decode_json, StoreError, StoreResult};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use sqlx::{FromRow, Sqlite, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

fn parse_session_ids_json(session_ids_json: Option<&str>) -> Option<Vec<SessionIdBytes>> {
    let raw = session_ids_json?;
    let list: Vec<String> = serde_json::from_str(raw).unwrap_or_default();
    Some(
        list.into_iter()
            .filter_map(|s| parse_canonical_session_id_parts(&s).map(|(h, _)| h))
            .collect(),
    )
}

fn kind_from_tables(tables: ConversationRecordTables) -> ConversationRecordKind {
    if tables.is_web {
        ConversationRecordKind::Web
    } else {
        ConversationRecordKind::Session
    }
}

pub(crate) async fn load_search_session_ids_by_id_fragment_sqlx(
    pool: &SqlitePool,
    tables: ConversationRecordTables,
    fragment: &str,
) -> StoreResult<BTreeSet<String>> {
    let kind = kind_from_tables(tables);
    let mut candidate_bytes: BTreeSet<SessionIdBytes> = BTreeSet::new();

    if let Some((sess_lookup, _, _)) = parse_session_id_prefix(fragment) {
        for (head, _, _) in query_sessions_by_binary_lookup(pool, kind, &sess_lookup, 200).await? {
            candidate_bytes.insert(head);
        }
    }
    if let Some(parsed) = crate::domain::parse_id_key_prefix(fragment) {
        for (_, sid, _) in
            query_turns_by_id_key(pool, kind, &parsed.lookup, &parsed.normalized_hex, 200).await?
        {
            if let Some((head, _)) = parse_canonical_session_id_parts(&sid) {
                candidate_bytes.insert(head);
            }
        }
        for (sid, turn_id, part_index, _) in
            query_part_index_by_id_key(pool, kind, &parsed.lookup, 200).await?
        {
            let full_id =
                crate::domain::id::derive_part_id(tables.part_id_prefix, &turn_id, part_index);
            let hash_part = full_id
                .strip_prefix(&format!("{}-", tables.part_id_prefix))
                .unwrap_or(&full_id);
            if hash_part.starts_with(&parsed.normalized_hex) {
                if let Some((head, _)) = parse_canonical_session_id_parts(&sid) {
                    candidate_bytes.insert(head);
                }
            }
        }
    }

    let mut verified = BTreeSet::new();
    let all_candidates: Vec<SessionIdBytes> = candidate_bytes.into_iter().collect();
    for chunk in all_candidates.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT session_id, id_hash_tail FROM {} WHERE missing = 0 AND session_id IN (",
            tables.sessions
        ));
        let mut sep = qb.separated(", ");
        for head in chunk {
            sep.push_bind(head.as_slice());
        }
        sep.push_unseparated(")");
        let rows = qb
            .build()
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
                verified.insert(format_canonical_session_id(kind, &head, &tail));
            }
        }
    }
    Ok(verified)
}

pub(crate) async fn load_search_sessions_sqlx(
    pool: &SqlitePool,
    tables: ConversationRecordTables,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    session_ids_json: Option<&str>,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let kind = kind_from_tables(tables);
    let filter_bytes = parse_session_ids_json(session_ids_json);
    if matches!(filter_bytes.as_deref(), Some([])) {
        return Ok(Vec::new());
    }

    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT s.session_id, s.id_hash_tail, s.source_id, s.adapter_id, s.external_id, \
                s.title, {project_path_expr} AS project_path, s.started_at, s.updated_at, \
                s.source_locator, s.source_fingerprint, s.missing, s.created_at, s.imported_at, \
                {session_metadata_expr} s.turn_count, \
                {latest_prompt_expr} AS latest_prompt \
         FROM {sessions} s WHERE 1 = 1 ",
        sessions = tables.sessions,
        project_path_expr = tables.session_project_path_expr,
        session_metadata_expr = tables.session_metadata_expr,
        latest_prompt_expr = if tables.is_web {
            "NULL"
        } else {
            "s.latest_prompt_preview"
        },
    ));
    if let Some(a) = adapter_id {
        qb.push("AND s.adapter_id = ").push_bind(a).push(" ");
    }
    if let Some(src) = source_id {
        qb.push("AND s.source_id = ").push_bind(src).push(" ");
    }
    if let Some(ref ids) = filter_bytes {
        qb.push("AND s.session_id IN (");
        let mut sep = qb.separated(", ");
        for sid in ids {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(") ");
    }
    qb.push("ORDER BY COALESCE(s.updated_at, s.imported_at) DESC, s.title ASC");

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
        let id = format_canonical_session_id(kind, &head, &tail);
        let turn_count: i64 = row.try_get("turn_count").map_err(StoreError::external)?;
        let session = ConversationSession {
            id,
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
        };
        let latest_prompt: Option<String> =
            row.try_get("latest_prompt").map_err(StoreError::external)?;
        out.push(ConversationSessionListItem {
            session,
            short_id: String::new(),
            turn_count: usize::try_from(turn_count).unwrap_or(0),
            latest_prompt: latest_prompt.filter(|s| !s.is_empty()),
            window_turn_count: None,
            window_start_turn_index: None,
            window_start_prompt: None,
            window_end_turn_index: None,
            window_end_prompt: None,
            model_tags: Vec::new(),
        });
    }
    Ok(out)
}

async fn load_scoped_three_tier_rows(
    pool: &SqlitePool,
    tables: ConversationRecordTables,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    session_ids_json: Option<&str>,
) -> StoreResult<(
    Vec<sqlx::sqlite::SqliteRow>,
    HashMap<(SessionIdBytes, i64), TurnQaV1>,
    HashMap<(SessionIdBytes, i64), TurnDocV1>,
)> {
    let filter_bytes = parse_session_ids_json(session_ids_json);
    if matches!(filter_bytes.as_deref(), Some([])) {
        return Ok((Vec::new(), HashMap::new(), HashMap::new()));
    }
    let usage_col = if tables.is_web {
        "NULL AS usage_json"
    } else {
        "t.usage_json"
    };
    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(format!(
        "SELECT t.session_id, s.id_hash_tail, s.adapter_id, t.turn_index, \
                t.parent_turn_idx, t.prompt_kind, t.prompt_tag, t.turn_kind, \
                t.agent_role, t.title, t.started_at, t.ended_at, t.model, \
                t.imported_at, {usage_col} \
         FROM {} t JOIN {} s ON s.session_id = t.session_id WHERE 1 = 1 ",
        tables.turns, tables.sessions
    ));
    if let Some(a) = adapter_id {
        qb.push("AND s.adapter_id = ").push_bind(a).push(" ");
    }
    if let Some(src) = source_id {
        qb.push("AND s.source_id = ").push_bind(src).push(" ");
    }
    if let Some(ref ids) = filter_bytes {
        qb.push("AND s.session_id IN (");
        let mut sep = qb.separated(", ");
        for sid in ids {
            sep.push_bind(sid.as_slice());
        }
        sep.push_unseparated(") ");
    }
    qb.push("ORDER BY t.session_id ASC, t.turn_index ASC");
    let turn_rows = qb
        .build()
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    if turn_rows.is_empty() {
        return Ok((turn_rows, HashMap::new(), HashMap::new()));
    }

    let mut session_set: BTreeSet<SessionIdBytes> = BTreeSet::new();
    for row in &turn_rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        if let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) {
            session_set.insert(head);
        }
    }
    let session_list: Vec<SessionIdBytes> = session_set.into_iter().collect();

    let mut qa_map = HashMap::new();
    let mut doc_map = HashMap::new();
    for chunk in session_list.chunks(200) {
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
            let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
                continue;
            };
            let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
            qa_map.insert((head, idx), decode_turn_qa_row(&row)?);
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
            let Ok(head) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
                continue;
            };
            let idx: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
            doc_map.insert((head, idx), decode_turn_doc_row(&row)?);
        }
    }

    Ok((turn_rows, qa_map, doc_map))
}

/// 检索水合直接按会话装载轮次（按 `turn_index` 排序），不再构造任何分组壳。
pub(super) async fn load_search_turns_sqlx(
    pool: &SqlitePool,
    tables: ConversationRecordTables,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    session_ids_json: Option<&str>,
) -> StoreResult<BTreeMap<String, Vec<ConversationTurn>>> {
    let kind = kind_from_tables(tables);
    let turn_prefix = tables.turn_id_prefix.trim_end_matches('-');
    let (turn_rows, mut qa_map, mut doc_map) =
        load_scoped_three_tier_rows(pool, tables, adapter_id, source_id, session_ids_json).await?;
    let mut turns_by_session = BTreeMap::<String, Vec<ConversationTurn>>::new();
    for row in turn_rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let canonical_sid = format_canonical_session_id(kind, &head, &tail);
        let turn_id = derive_turn_id(turn_prefix, &canonical_sid, turn_index);
        let parent_turn_idx: Option<i64> = row
            .try_get("parent_turn_idx")
            .map_err(StoreError::external)?;
        let parent_turn_id =
            parent_turn_idx.map(|i| derive_turn_id(turn_prefix, &canonical_sid, i));
        let qa = qa_map.remove(&(head, turn_index)).unwrap_or_default();
        let doc = doc_map.remove(&(head, turn_index)).unwrap_or_default();
        let process = doc
            .process
            .as_ref()
            .filter(|p| !p.is_empty())
            .and_then(|p| serde_json::to_string(p).ok());
        let usage_json: Option<String> = row.try_get("usage_json").map_err(StoreError::external)?;
        let turn = ConversationTurn {
            id: turn_id,
            session_id: canonical_sid.clone(),
            turn_index,
            prompt: qa.p,
            title: row.try_get("title").map_err(StoreError::external)?,
            started_at: row.try_get("started_at").map_err(StoreError::external)?,
            ended_at: row.try_get("ended_at").map_err(StoreError::external)?,
            imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
            model: row.try_get("model").map_err(StoreError::external)?,
            process,
            response: qa.r,
            turn_kind: row.try_get("turn_kind").map_err(StoreError::external)?,
            agent_role: row.try_get("agent_role").map_err(StoreError::external)?,
            parent_turn_id,
            usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
            prompt_kind: row.try_get("prompt_kind").map_err(StoreError::external)?,
            prompt_tag: row.try_get("prompt_tag").map_err(StoreError::external)?,
        };
        turns_by_session
            .entry(canonical_sid)
            .or_default()
            .push(turn);
    }
    Ok(turns_by_session)
}

pub(super) async fn load_search_parts_sqlx(
    pool: &SqlitePool,
    tables: ConversationRecordTables,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    session_ids_json: Option<&str>,
) -> StoreResult<BTreeMap<String, Vec<ConversationPart>>> {
    let kind = kind_from_tables(tables);
    let turn_prefix = tables.turn_id_prefix.trim_end_matches('-');
    let (turn_rows, mut qa_map, mut doc_map) =
        load_scoped_three_tier_rows(pool, tables, adapter_id, source_id, session_ids_json).await?;
    let mut translations_by_session: HashMap<SessionIdBytes, HashMap<[u8; 32], String>> =
        HashMap::new();
    let mut parts_by_turn = BTreeMap::<String, Vec<ConversationPart>>::new();

    for row in turn_rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let turn_adapter_id: String = row.try_get("adapter_id").map_err(StoreError::external)?;
        let canonical_sid = format_canonical_session_id(kind, &head, &tail);
        let turn_id = derive_turn_id(turn_prefix, &canonical_sid, turn_index);
        let qa = qa_map.remove(&(head, turn_index)).unwrap_or_default();
        let doc = doc_map.remove(&(head, turn_index)).unwrap_or_default();
        let triad_parts: Vec<TriadPart> = doc
            .parts
            .iter()
            .map(StoredTurnPart::to_triad_part)
            .collect();
        let mut restored = merge_turn_triad(
            &turn_adapter_id,
            tables.part_id_prefix,
            &turn_id,
            &qa.p,
            doc.process.as_ref(),
            qa.r.as_deref(),
            &triad_parts,
        );
        if let std::collections::hash_map::Entry::Vacant(e) = translations_by_session.entry(head) {
            let map = load_session_translations_map_sqlx(pool, kind, &head).await?;
            e.insert(map);
        }
        if let Some(trans) = translations_by_session.get(&head) {
            hydrate_parts_with_translations(&mut restored, trans);
        }
        parts_by_turn.insert(turn_id, restored);
    }

    Ok(parts_by_turn)
}

pub(super) struct ConversationSearchEntry {
    pub(super) card_type: ConversationSearchCardType,
    pub(super) block_id: String,
    pub(super) text: String,
    pub(super) semantic_role: Option<String>,
}

pub(super) fn content_card_type_value(value: &str) -> Option<ConversationSearchCardType> {
    crate::domain::projection::is_valid_card_kind(value)
        .then(|| ConversationSearchCardType::new(value))
}

#[derive(Clone, Copy)]
pub(super) enum SearchTimeBound {
    Since,
    Until,
}

pub(super) fn parse_search_time_bound(
    value: Option<&str>,
    bound: SearchTimeBound,
) -> StoreResult<Option<DateTime<Utc>>> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if let Ok(parsed) = DateTime::parse_from_rfc3339(value) {
        return Ok(Some(parsed.with_timezone(&Utc)));
    }
    if let Ok(date) = NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        let time = match bound {
            SearchTimeBound::Since => NaiveTime::from_hms_opt(0, 0, 0),
            SearchTimeBound::Until => NaiveTime::from_hms_nano_opt(23, 59, 59, 999_999_999),
        }
        .expect("valid search time bound");
        return Ok(Some(DateTime::from_naive_utc_and_offset(
            date.and_time(time),
            Utc,
        )));
    }
    Err(StoreError::Validation(format!(
        "invalid conversation search time {value:?}; use RFC3339 or YYYY-MM-DD"
    )))
}

pub(super) fn conversation_session_search_time(
    session: &ConversationSession,
) -> Option<DateTime<Utc>> {
    session
        .started_at
        .as_deref()
        .and_then(crate::domain::parse_conversation_timestamp)
        .or_else(|| {
            session
                .updated_at
                .as_deref()
                .and_then(crate::domain::parse_conversation_timestamp)
        })
        .or_else(|| parse_rfc3339_utc(&session.imported_at))
}

pub(super) fn parse_rfc3339_utc(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim())
        .ok()
        .map(|value| value.with_timezone(&Utc))
}

pub(super) fn search_entries_for_part(
    part: &ConversationPart,
    adapter_id: &str,
    card_kinds: &[ConversationCardKindDefinition],
) -> Vec<ConversationSearchEntry> {
    crate::domain::projection::project_conversation_content_cards(part, adapter_id, card_kinds)
        .unwrap_or_default()
        .into_iter()
        .map(|card| {
            let semantic_role = card
                .semantic_role
                .clone()
                .or_else(|| {
                    card_kinds
                        .iter()
                        .find(|definition| definition.id == card.kind)
                        .and_then(|definition| definition.semantic_role.clone())
                })
                .or_else(|| {
                    card.kind
                        .rsplit_once('.')
                        .map(|(_, value)| value.to_string())
                });
            ConversationSearchEntry {
                card_type: ConversationSearchCardType::new(card.kind),
                block_id: card.node_id,
                text: card.body,
                semantic_role,
            }
        })
        .collect()
}

#[derive(Debug, FromRow)]
pub(super) struct AdapterCardKindsRow {
    id: String,
    card_kinds_json: String,
}

pub(super) async fn load_search_adapter_card_kinds_sqlx(
    pool: &SqlitePool,
) -> StoreResult<BTreeMap<String, Vec<ConversationCardKindDefinition>>> {
    let rows = sqlx::query_as::<_, AdapterCardKindsRow>(
        "SELECT id, card_kinds_json FROM conversation_adapters",
    )
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    rows.into_iter()
        .map(|row| {
            let definitions = decode_json(row.card_kinds_json)?;
            Ok((row.id, definitions))
        })
        .collect()
}
