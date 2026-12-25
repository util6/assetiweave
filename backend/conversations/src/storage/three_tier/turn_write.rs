//! 3-tier turn write primitives, content hashing, part index extraction, and
//! hot session stats aggregation (#492).

use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, Sqlite};

use super::turn_io::decode_turn_qa_row;
use super::ThreeTierTables;
use crate::model::id::{
    derive_part_id, derive_part_id_key, derive_turn_id, derive_turn_id_key, SessionIdBytes,
};
use crate::model::triad::TurnProcess;
use crate::model::turn_doc::{
    compute_turn_metrics, encode_turn_doc, encode_turn_qa, extract_and_strip_translations,
    StoredTurnPart, TurnDocV1, TurnHotMetrics, TURN_DOC_SCHEMA_VERSION_V1,
};
use crate::model::ConversationRecordKind;
use crate::pricing::usage::TurnUsage;
use crate::storage::snapshot::PreparedTurn;
use crate::translation::translations::upsert_translation_sqlx_tx;
use asset_core::db::{StoreError, StoreResult};

const PART_INDEX_INSERT_CHUNK: usize = 120;
const LATEST_PROMPT_PREVIEW_MAX_CHARS: usize = 160;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartIndexEntry {
    pub id_key: [u8; 8],
    pub part_index: i64,
}

#[derive(Debug, Clone)]
pub struct ThreeTierTurnMeta {
    pub session_id: SessionIdBytes,
    pub turn_index: i64,
    pub id_key: [u8; 8],
    pub parent_turn_idx: Option<i64>,
    pub prompt_kind: Option<String>,
    pub prompt_tag: Option<String>,
    pub turn_kind: Option<String>,
    pub agent_role: Option<String>,
    pub title: Option<String>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub imported_at: String,
    pub model: Option<String>,
    pub usage_json: Option<String>,
    pub metrics: TurnHotMetrics,
    pub content_hash: [u8; 32],
}

#[derive(Debug, Clone)]
pub struct PreparedThreeTierTurn {
    pub meta: ThreeTierTurnMeta,
    pub qa_codec: i64,
    pub qa_blob: Vec<u8>,
    pub doc: Option<(i64, i64, Vec<u8>)>,
    pub part_index_entries: Vec<PartIndexEntry>,
    pub translations: Vec<([u8; 32], String)>,
    pub(crate) skill_invocations: Vec<crate::storage::skill_invocations::PreparedSkillInvocation>,
}

/// Extracts all derived `*_part_index` rows (command items, retained parts, and response).
pub fn extract_part_index_entries(
    kind: ConversationRecordKind,
    canonical_turn_id: &str,
    process: Option<&TurnProcess>,
    parts: &[StoredTurnPart],
    answer_part_idx: Option<i64>,
) -> Vec<PartIndexEntry> {
    let tables = ThreeTierTables::for_kind(kind);
    let mut entries = Vec::new();
    let mut push_seq = |seq: i64| {
        let part_id = derive_part_id(tables.part_id_prefix, canonical_turn_id, seq);
        if let Some(id_key) = derive_part_id_key(&part_id) {
            entries.push(PartIndexEntry {
                id_key,
                part_index: seq,
            });
        }
    };
    if let Some(proc_val) = process {
        for item in &proc_val.items {
            push_seq(item.seq);
        }
    }
    for part in parts {
        push_seq(part.part_index);
    }
    if let Some(ans_seq) = answer_part_idx {
        push_seq(ans_seq);
    }
    entries.sort_by_key(|e| (e.id_key, e.part_index));
    entries.dedup();
    entries
}

/// Deterministic content hash over durable turn facts (excludes translations and `imported_at`).
#[allow(clippy::too_many_arguments)]
pub fn compute_turn_content_hash(
    canonical_turn_id: &str,
    turn_index: i64,
    prompt: &str,
    response: Option<&str>,
    started_at: &str,
    ended_at: Option<&str>,
    model: Option<&str>,
    usage_json: Option<&str>,
    doc: &TurnDocV1,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_str(&mut hasher, canonical_turn_id);
    hasher.update(turn_index.to_le_bytes());
    hash_str(&mut hasher, prompt);
    hash_opt_str(&mut hasher, response);
    hash_str(&mut hasher, started_at);
    hash_opt_str(&mut hasher, ended_at);
    hash_opt_str(&mut hasher, model);
    hash_opt_str(&mut hasher, usage_json);
    let doc_bytes = serde_json::to_vec(doc).unwrap_or_default();
    hasher.update((doc_bytes.len() as u64).to_le_bytes());
    hasher.update(&doc_bytes);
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

pub(crate) fn parse_parent_turn_idx(
    canonical_session_id: &str,
    turn_id_prefix: &str,
    parent_turn_id: Option<&str>,
    max_turn_index: i64,
) -> Option<i64> {
    let target = parent_turn_id?.trim();
    if target.is_empty() {
        return None;
    }
    let limit = max_turn_index.clamp(0, 1024);
    (0..=limit).find(|idx| derive_turn_id(turn_id_prefix, canonical_session_id, *idx) == target)
}

/// Converts a domain `PreparedTurn` into compressed 3-tier rows and extracted sidecar translations.
pub(crate) fn prepare_three_tier_turn(
    kind: ConversationRecordKind,
    session_id: SessionIdBytes,
    canonical_session_id: &str,
    prepared: &PreparedTurn,
    sibling_turn_count: i64,
) -> StoreResult<PreparedThreeTierTurn> {
    let tables = ThreeTierTables::for_kind(kind);
    let turn = &prepared.turn;
    let canonical_turn_id =
        derive_turn_id(tables.turn_id_prefix, canonical_session_id, turn.turn_index);
    let id_key = derive_turn_id_key(&canonical_turn_id).unwrap_or([0u8; 8]);

    let mut process_opt: Option<TurnProcess> = turn
        .process
        .as_deref()
        .and_then(|json| serde_json::from_str(json).ok());
    let translations = extract_and_strip_translations(
        process_opt.as_mut(),
        turn.response.as_deref(),
        &prepared.parts,
    );
    let stored_parts: Vec<StoredTurnPart> = prepared
        .parts
        .iter()
        .map(StoredTurnPart::from_triad_part)
        .collect();
    let process_clean = process_opt.filter(|p| !p.is_empty());

    let metrics = compute_turn_metrics(
        &turn.prompt,
        turn.response.as_deref(),
        process_clean.as_ref(),
        &stored_parts,
    );
    let parent_turn_idx = parse_parent_turn_idx(
        canonical_session_id,
        tables.turn_id_prefix,
        turn.parent_turn_id.as_deref().or_else(|| {
            process_clean
                .as_ref()
                .and_then(|p| p.parent_turn_id.as_deref())
        }),
        sibling_turn_count,
    );
    let usage_json = if tables.has_usage {
        turn.usage.as_ref().and_then(TurnUsage::encode_json)
    } else {
        None
    };

    let doc_struct = TurnDocV1 {
        process: process_clean,
        parts: stored_parts,
    };
    let content_hash = compute_turn_content_hash(
        &canonical_turn_id,
        turn.turn_index,
        &turn.prompt,
        turn.response.as_deref(),
        &turn.started_at,
        turn.ended_at.as_deref(),
        turn.model.as_deref(),
        usage_json.as_deref(),
        &doc_struct,
    );
    let (qa_codec, qa_blob) =
        encode_turn_qa(&turn.prompt, turn.response.as_deref()).map_err(StoreError::external)?;
    let doc = if doc_struct.is_empty() {
        None
    } else {
        let (doc_codec, doc_blob) = encode_turn_doc(&doc_struct).map_err(StoreError::external)?;
        Some((TURN_DOC_SCHEMA_VERSION_V1, doc_codec, doc_blob))
    };
    let part_index_entries = extract_part_index_entries(
        kind,
        &canonical_turn_id,
        doc_struct.process.as_ref(),
        &doc_struct.parts,
        metrics.answer_part_idx,
    );

    let prompt_kind = turn.prompt_kind.clone().or_else(|| {
        doc_struct
            .process
            .as_ref()
            .and_then(|p| p.prompt_kind.clone())
    });
    let prompt_tag = turn.prompt_tag.clone().or_else(|| {
        doc_struct
            .process
            .as_ref()
            .and_then(|p| p.prompt_tag.clone())
    });
    let turn_kind = turn.turn_kind.clone().or_else(|| {
        doc_struct
            .process
            .as_ref()
            .and_then(|p| p.turn_kind.clone())
    });
    let agent_role = turn.agent_role.clone().or_else(|| {
        doc_struct
            .process
            .as_ref()
            .and_then(|p| p.agent_role.clone())
    });
    let title = turn
        .title
        .clone()
        .or_else(|| doc_struct.process.as_ref().and_then(|p| p.title.clone()));

    let skill_invocations = if !tables.is_web {
        crate::storage::skill_invocations::prepare_turn_skill_invocations(
            session_id,
            turn.turn_index,
            &turn.prompt,
            &prepared.skill_mentions,
        )
    } else {
        Vec::new()
    };

    Ok(PreparedThreeTierTurn {
        meta: ThreeTierTurnMeta {
            session_id,
            turn_index: turn.turn_index,
            id_key,
            parent_turn_idx,
            prompt_kind,
            prompt_tag,
            turn_kind,
            agent_role,
            title,
            started_at: turn.started_at.clone(),
            ended_at: turn.ended_at.clone(),
            imported_at: turn.imported_at.clone(),
            model: turn.model.clone(),
            usage_json,
            metrics,
            content_hash,
        },
        qa_codec,
        qa_blob,
        doc,
        part_index_entries,
        translations,
        skill_invocations,
    })
}

pub async fn insert_three_tier_turn_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    prepared: &PreparedThreeTierTurn,
) -> StoreResult<()> {
    let tables = ThreeTierTables::for_kind(kind);
    let m = &prepared.meta;
    if tables.has_usage {
        let sql = format!(
            "INSERT INTO {} (\
                session_id, turn_index, id_key, parent_turn_idx, prompt_kind, prompt_tag, \
                turn_kind, agent_role, title, started_at, ended_at, imported_at, model, usage_json, \
                qa_chars, detail_chars, cards_count, activity_flags, answer_part_idx, content_hash\
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
            tables.turns
        );
        sqlx::query(AssertSqlSafe(sql))
            .bind(m.session_id.as_slice())
            .bind(m.turn_index)
            .bind(m.id_key.as_slice())
            .bind(m.parent_turn_idx)
            .bind(&m.prompt_kind)
            .bind(&m.prompt_tag)
            .bind(&m.turn_kind)
            .bind(&m.agent_role)
            .bind(&m.title)
            .bind(&m.started_at)
            .bind(&m.ended_at)
            .bind(&m.imported_at)
            .bind(&m.model)
            .bind(&m.usage_json)
            .bind(m.metrics.qa_chars)
            .bind(m.metrics.detail_chars)
            .bind(m.metrics.cards_count)
            .bind(m.metrics.activity_flags)
            .bind(m.metrics.answer_part_idx)
            .bind(m.content_hash.as_slice())
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    } else {
        let sql = format!(
            "INSERT INTO {} (\
                session_id, turn_index, id_key, parent_turn_idx, prompt_kind, prompt_tag, \
                turn_kind, agent_role, title, started_at, ended_at, imported_at, model, \
                qa_chars, detail_chars, cards_count, activity_flags, answer_part_idx, content_hash\
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            tables.turns
        );
        sqlx::query(AssertSqlSafe(sql))
            .bind(m.session_id.as_slice())
            .bind(m.turn_index)
            .bind(m.id_key.as_slice())
            .bind(m.parent_turn_idx)
            .bind(&m.prompt_kind)
            .bind(&m.prompt_tag)
            .bind(&m.turn_kind)
            .bind(&m.agent_role)
            .bind(&m.title)
            .bind(&m.started_at)
            .bind(&m.ended_at)
            .bind(&m.imported_at)
            .bind(&m.model)
            .bind(m.metrics.qa_chars)
            .bind(m.metrics.detail_chars)
            .bind(m.metrics.cards_count)
            .bind(m.metrics.activity_flags)
            .bind(m.metrics.answer_part_idx)
            .bind(m.content_hash.as_slice())
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    }

    let qa_sql = format!(
        "INSERT INTO {} (session_id, turn_index, codec, qa_blob) VALUES (?1, ?2, ?3, ?4)",
        tables.qa
    );
    sqlx::query(AssertSqlSafe(qa_sql))
        .bind(m.session_id.as_slice())
        .bind(m.turn_index)
        .bind(prepared.qa_codec)
        .bind(&prepared.qa_blob)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    if let Some((schema_ver, doc_codec, ref doc_blob)) = prepared.doc {
        let doc_sql = format!(
            "INSERT INTO {} (session_id, turn_index, schema_ver, codec, doc_blob) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            tables.docs
        );
        sqlx::query(AssertSqlSafe(doc_sql))
            .bind(m.session_id.as_slice())
            .bind(m.turn_index)
            .bind(schema_ver)
            .bind(doc_codec)
            .bind(doc_blob)
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    }

    for chunk in prepared.part_index_entries.chunks(PART_INDEX_INSERT_CHUNK) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "INSERT OR IGNORE INTO {} (id_key, session_id, turn_index, part_index) ",
            tables.part_index
        ));
        builder.push_values(chunk, |mut b, entry| {
            b.push_bind(entry.id_key.as_slice())
                .push_bind(m.session_id.as_slice())
                .push_bind(m.turn_index)
                .push_bind(entry.part_index);
        });
        builder
            .build()
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    }

    if !prepared.translations.is_empty() {
        let now = Utc::now().to_rfc3339();
        for (hash, text) in &prepared.translations {
            upsert_translation_sqlx_tx(conn, kind, &m.session_id, hash, text, &now).await?;
        }
    }
    if !tables.is_web && !prepared.skill_invocations.is_empty() {
        crate::storage::skill_invocations::insert_turn_skill_invocations_tx(
            conn,
            &prepared.skill_invocations,
        )
        .await?;
    }
    Ok(())
}

/// Offline reprojection update: touches ONLY `*_turn_docs`, `*_part_index`, and
/// derived hot columns on `*_turns`. Never touches `*_turn_qa` or `*_translations` (#492).
#[allow(clippy::too_many_arguments)]
pub async fn update_reprojected_turn_doc_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
    turn_index: i64,
    doc: &TurnDocV1,
    metrics: TurnHotMetrics,
    content_hash: &[u8; 32],
    part_index_entries: &[PartIndexEntry],
) -> StoreResult<()> {
    let tables = ThreeTierTables::for_kind(kind);
    let del_doc = format!(
        "DELETE FROM {} WHERE session_id = ?1 AND turn_index = ?2",
        tables.docs
    );
    sqlx::query(AssertSqlSafe(del_doc))
        .bind(session_id.as_slice())
        .bind(turn_index)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    if !doc.is_empty() {
        let (codec, blob) = encode_turn_doc(doc).map_err(StoreError::external)?;
        let ins_doc = format!(
            "INSERT INTO {} (session_id, turn_index, schema_ver, codec, doc_blob) VALUES (?1, ?2, ?3, ?4, ?5)",
            tables.docs
        );
        sqlx::query(AssertSqlSafe(ins_doc))
            .bind(session_id.as_slice())
            .bind(turn_index)
            .bind(TURN_DOC_SCHEMA_VERSION_V1)
            .bind(codec)
            .bind(&blob)
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    }

    let del_pi = format!(
        "DELETE FROM {} WHERE session_id = ?1 AND turn_index = ?2",
        tables.part_index
    );
    sqlx::query(AssertSqlSafe(del_pi))
        .bind(session_id.as_slice())
        .bind(turn_index)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    for chunk in part_index_entries.chunks(PART_INDEX_INSERT_CHUNK) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "INSERT OR IGNORE INTO {} (id_key, session_id, turn_index, part_index) ",
            tables.part_index
        ));
        builder.push_values(chunk, |mut b, entry| {
            b.push_bind(entry.id_key.as_slice())
                .push_bind(session_id.as_slice())
                .push_bind(turn_index)
                .push_bind(entry.part_index);
        });
        builder
            .build()
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    }

    let upd_turn = format!(
        "UPDATE {} SET detail_chars = ?1, cards_count = ?2, activity_flags = ?3, \
                answer_part_idx = ?4, content_hash = ?5 \
         WHERE session_id = ?6 AND turn_index = ?7",
        tables.turns
    );
    sqlx::query(AssertSqlSafe(upd_turn))
        .bind(metrics.detail_chars)
        .bind(metrics.cards_count)
        .bind(metrics.activity_flags)
        .bind(metrics.answer_part_idx)
        .bind(content_hash.as_slice())
        .bind(session_id.as_slice())
        .bind(turn_index)
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// Recomputes and updates `turn_count`, `qa_chars`, `detail_chars`, and
/// `latest_prompt_preview` on `*_sessions`.
pub async fn refresh_session_hot_stats_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
) -> StoreResult<()> {
    let tables = ThreeTierTables::for_kind(kind);
    let agg_sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(qa_chars), 0), COALESCE(SUM(detail_chars), 0), MAX(turn_index) \
         FROM {} WHERE session_id = ?1",
        tables.turns
    );
    let (turn_count, qa_chars, detail_chars, max_turn_idx): (i64, i64, i64, Option<i64>) =
        sqlx::query_as(AssertSqlSafe(agg_sql))
            .bind(session_id.as_slice())
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    let latest_prompt_preview = if let Some(turn_idx) = max_turn_idx {
        let qa_sql = format!(
            "SELECT codec, qa_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
            tables.qa
        );
        if let Some(row) = sqlx::query(AssertSqlSafe(qa_sql))
            .bind(session_id.as_slice())
            .bind(turn_idx)
            .fetch_optional(&mut *conn)
            .await
            .map_err(StoreError::external)?
        {
            decode_turn_qa_row(&row)
                .map(|qa| truncate_preview(&qa.p))
                .unwrap_or_default()
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    let upd_sql = format!(
        "UPDATE {} SET turn_count = ?1, qa_chars = ?2, detail_chars = ?3, latest_prompt_preview = ?4 \
         WHERE session_id = ?5",
        tables.sessions
    );
    sqlx::query(AssertSqlSafe(upd_sql))
        .bind(turn_count)
        .bind(qa_chars)
        .bind(detail_chars)
        .bind(latest_prompt_preview)
        .bind(session_id.as_slice())
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

fn truncate_preview(prompt: &str) -> String {
    prompt
        .chars()
        .take(LATEST_PROMPT_PREVIEW_MAX_CHARS)
        .collect()
}
