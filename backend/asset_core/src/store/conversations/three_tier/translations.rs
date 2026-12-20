//! Content-addressed translation sidecar `(session_id, content_hash)` (#492).

use std::collections::HashMap;

use chrono::Utc;
use sqlx::{AssertSqlSafe, Row, Sqlite, SqlitePool, Transaction};

use super::turn_io::{build_session_canonical_id, decode_turn_doc_row, decode_turn_qa_row};
use super::ThreeTierTables;
use crate::backend::domain::conversations::id::{
    derive_part_id, derive_part_id_key, derive_turn_id, translation_content_hash, SessionIdBytes,
};
use crate::backend::domain::conversations::{
    ConversationPart, ConversationPartKind, ConversationRecordKind,
};
use crate::backend::store::{StoreError, StoreResult};

pub async fn load_session_translations_map_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
) -> StoreResult<HashMap<[u8; 32], String>> {
    let tables = ThreeTierTables::for_kind(kind);
    let sql = format!(
        "SELECT content_hash, translated_text FROM {} WHERE session_id = ?1",
        tables.translations
    );
    let rows = sqlx::query(AssertSqlSafe(sql))
        .bind(session_id.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut out = HashMap::with_capacity(rows.len());
    for row in rows {
        let hash_vec: Vec<u8> = row.try_get("content_hash").map_err(StoreError::external)?;
        let Ok(hash) = <[u8; 32]>::try_from(hash_vec.as_slice()) else {
            continue;
        };
        let text: String = row
            .try_get("translated_text")
            .map_err(StoreError::external)?;
        out.insert(hash, text);
    }
    Ok(out)
}

pub async fn upsert_translation_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    session_id: &SessionIdBytes,
    content_hash: &[u8; 32],
    translated_text: &str,
    updated_at: &str,
) -> StoreResult<()> {
    let tables = ThreeTierTables::for_kind(kind);
    let sql = format!(
        "INSERT INTO {} (session_id, content_hash, translated_text, updated_at) \
         VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT(session_id, content_hash) DO UPDATE SET \
             translated_text = excluded.translated_text, \
             updated_at = excluded.updated_at",
        tables.translations
    );
    sqlx::query(AssertSqlSafe(sql))
        .bind(session_id.as_slice())
        .bind(content_hash.as_slice())
        .bind(translated_text)
        .bind(updated_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

/// Re-attaches content-addressed translations to restored parts regardless of
/// `part_index` shifts caused by adapter upgrades.
pub fn hydrate_parts_with_translations(
    parts: &mut [ConversationPart],
    translations: &HashMap<[u8; 32], String>,
) {
    if translations.is_empty() {
        return;
    }
    for part in parts {
        let source = if part.kind == ConversationPartKind::Command {
            part.command.as_deref().or(part.text.as_deref())
        } else {
            part.text.as_deref().or(part.command.as_deref())
        };
        let Some(source) = source.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let hash = translation_content_hash(source);
        if let Some(translated) = translations.get(&hash) {
            part.translated_text = Some(translated.clone());
        }
    }
}

/// Resolves `part_id` via `*_part_index`, extracts the card's source text from
/// ONLY its owning turn's warm QA blob (if answer) or cold doc blob (otherwise),
/// and upserts `(session_id, SHA256(source_text))` into `*_translations`.
pub async fn update_part_translation_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    part_id: &str,
    translated_text: &str,
) -> StoreResult<()> {
    let id_key = derive_part_id_key(part_id)
        .ok_or_else(|| StoreError::NotFound(format!("invalid part id: {part_id}")))?;
    let tables = ThreeTierTables::for_kind(kind);

    let index_sql = format!(
        "SELECT pi.session_id, s.id_hash_tail, pi.turn_index, pi.part_index, t.answer_part_idx \
         FROM {pi} pi \
         JOIN {sessions} s ON s.session_id = pi.session_id \
         JOIN {turns} t ON t.session_id = pi.session_id AND t.turn_index = pi.turn_index \
         WHERE pi.id_key = ?1 \
         LIMIT 16",
        pi = tables.part_index,
        sessions = tables.sessions,
        turns = tables.turns,
    );
    let rows = sqlx::query(AssertSqlSafe(index_sql))
        .bind(id_key.as_slice())
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;

    let mut matched_target: Option<(SessionIdBytes, i64, i64, Option<i64>)> = None;
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(sid), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            <[u8; 16]>::try_from(tail_vec.as_slice()),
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
        if derived_pid == part_id {
            matched_target = Some((sid, turn_index, part_index, answer_part_idx));
            break;
        }
    }

    let Some((session_id, turn_index, part_index, answer_part_idx)) = matched_target else {
        return Err(StoreError::NotFound(format!("part not found: {part_id}")));
    };

    let source_text = if answer_part_idx == Some(part_index) {
        let qa_sql = format!(
            "SELECT codec, qa_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
            tables.qa
        );
        let qa_row = sqlx::query(AssertSqlSafe(qa_sql))
            .bind(session_id.as_slice())
            .bind(turn_index)
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?
            .ok_or_else(|| StoreError::NotFound(format!("turn QA missing for part: {part_id}")))?;
        let qa = decode_turn_qa_row(&qa_row)?;
        qa.r.filter(|s| !s.trim().is_empty())
    } else {
        let doc_sql = format!(
            "SELECT codec, doc_blob FROM {} WHERE session_id = ?1 AND turn_index = ?2",
            tables.docs
        );
        let doc_row = sqlx::query(AssertSqlSafe(doc_sql))
            .bind(session_id.as_slice())
            .bind(turn_index)
            .fetch_optional(pool)
            .await
            .map_err(StoreError::external)?
            .ok_or_else(|| StoreError::NotFound(format!("turn doc missing for part: {part_id}")))?;
        let doc = decode_turn_doc_row(&doc_row)?;
        let from_item = doc.process.as_ref().and_then(|p| {
            p.items
                .iter()
                .find(|i| i.seq == part_index)
                .and_then(|i| i.content.clone().or_else(|| i.summary.clone()))
        });
        from_item
            .or_else(|| {
                doc.parts
                    .iter()
                    .find(|p| p.part_index == part_index)
                    .and_then(|p| p.content.clone())
            })
            .filter(|s| !s.trim().is_empty())
    };

    let Some(source_text) = source_text else {
        return Err(StoreError::NotFound(format!(
            "part has no translatable source content: {part_id}"
        )));
    };

    let content_hash = translation_content_hash(&source_text);
    let now = Utc::now().to_rfc3339();
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    upsert_translation_sqlx_tx(
        &mut tx,
        kind,
        &session_id,
        &content_hash,
        translated_text,
        &now,
    )
    .await?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::Conversations,
    )
    .await?;
    crate::backend::store::conversations::search_index_repo::bump_conversation_search_source_revision_sqlx_tx(
        &mut tx,
    )
    .await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

#[cfg(test)]
#[path = "translations_tests.rs"]
mod tests;
