//! Storage primitives for deterministic Prompt skill invocations (#534 / #535).

use crate::model::id::{parse_canonical_session_id_parts, SessionIdBytes};
use crate::model::NormalizedSkillMention;
use asset_core::db::{StoreError, StoreResult};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sqlx::{Row, Sqlite, SqlitePool};

const INSERT_CHUNK_SIZE: usize = 80;

const ALLOWED_SYNTAX_KINDS: [&str; 6] = [
    "slash",
    "dollar",
    "at_skill",
    "codex_link",
    "codex_xml",
    "legacy_card",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocation {
    pub session_id: String,
    pub turn_index: i64,
    pub occurrence_index: i64,
    pub char_start: Option<i64>,
    pub char_end: Option<i64>,
    pub skill_slug: String,
    pub syntax_kind: String,
    pub raw_token: String,
    pub raw_skill_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PreparedSkillInvocation {
    pub session_id: SessionIdBytes,
    pub turn_index: i64,
    pub occurrence_index: i64,
    pub char_start: Option<i64>,
    pub char_end: Option<i64>,
    pub skill_slug: String,
    pub syntax_kind: String,
    pub raw_token: String,
    pub raw_skill_path: Option<String>,
}

/// Only visible main-session human turns contribute to skill invocation tracking.
pub(crate) fn is_turn_eligible_for_skill_invocations(
    session_user_visible: bool,
    prompt_kind: Option<&str>,
    turn_kind: Option<&str>,
) -> bool {
    if !session_user_visible {
        return false;
    }
    if prompt_kind
        .map(str::trim)
        .is_some_and(|v| v.eq_ignore_ascii_case("system"))
    {
        return false;
    }
    if turn_kind
        .map(str::trim)
        .is_some_and(|v| v.eq_ignore_ascii_case("subagent") || v.eq_ignore_ascii_case("agent"))
    {
        return false;
    }
    true
}

fn normalize_syntax_kind(raw: &str) -> Option<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    ALLOWED_SYNTAX_KINDS
        .iter()
        .copied()
        .find(|allowed| *allowed == lower)
}

pub(crate) fn prepare_turn_skill_invocations(
    session_id: SessionIdBytes,
    turn_index: i64,
    prompt: &str,
    mentions: &[NormalizedSkillMention],
) -> Vec<PreparedSkillInvocation> {
    if mentions.is_empty() {
        return Vec::new();
    }
    let prompt_utf16_len = prompt.encode_utf16().count() as i64;
    let mut out = Vec::with_capacity(mentions.len());
    for mention in mentions {
        let skill_slug = mention.slug.trim().to_ascii_lowercase();
        if skill_slug.is_empty() {
            continue;
        }
        let Some(syntax_kind) = normalize_syntax_kind(&mention.syntax_kind) else {
            continue;
        };
        let (char_start, char_end) = match (mention.char_start, mention.char_end) {
            (Some(start), Some(end)) if start >= 0 && start < end && end <= prompt_utf16_len => {
                (Some(start), Some(end))
            }
            _ => (None, None),
        };
        let raw_token = mention
            .raw_token
            .as_deref()
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        let raw_skill_path = mention
            .explicit_path
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        let occurrence_index = out.len() as i64;
        out.push(PreparedSkillInvocation {
            session_id,
            turn_index,
            occurrence_index,
            char_start,
            char_end,
            skill_slug,
            syntax_kind: syntax_kind.to_string(),
            raw_token,
            raw_skill_path,
        });
    }
    out
}

pub(crate) async fn insert_turn_skill_invocations_tx(
    conn: &mut sqlx::SqliteConnection,
    rows: &[PreparedSkillInvocation],
) -> StoreResult<()> {
    if rows.is_empty() {
        return Ok(());
    }
    for chunk in rows.chunks(INSERT_CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(
            "INSERT INTO conversation_skill_invocations (\
                session_id, turn_index, occurrence_index, char_start, char_end, \
                skill_slug, syntax_kind, raw_token, raw_skill_path\
             ) ",
        );
        builder.push_values(chunk, |mut b, row| {
            b.push_bind(row.session_id.as_slice())
                .push_bind(row.turn_index)
                .push_bind(row.occurrence_index)
                .push_bind(row.char_start)
                .push_bind(row.char_end)
                .push_bind(&row.skill_slug)
                .push_bind(&row.syntax_kind)
                .push_bind(&row.raw_token)
                .push_bind(&row.raw_skill_path);
        });
        builder
            .build()
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    }
    Ok(())
}

pub(crate) async fn delete_session_skill_invocations_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: SessionIdBytes,
) -> StoreResult<()> {
    sqlx::query("DELETE FROM conversation_skill_invocations WHERE session_id = ?1")
        .bind(session_id.as_slice())
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub(crate) async fn load_session_user_visible_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: SessionIdBytes,
) -> StoreResult<Option<bool>> {
    let visible: Option<i64> =
        sqlx::query_scalar("SELECT user_visible FROM conversation_sessions WHERE session_id = ?1")
            .bind(session_id.as_slice())
            .fetch_optional(&mut *conn)
            .await
            .map_err(StoreError::external)?;
    Ok(visible.map(|value| value != 0))
}

pub(crate) async fn delete_if_hidden_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: SessionIdBytes,
    user_visible: bool,
) -> StoreResult<()> {
    if user_visible {
        return Ok(());
    }
    delete_session_skill_invocations_tx(&mut *conn, session_id).await
}

pub(crate) async fn replace_session_skill_invocations_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: SessionIdBytes,
    rows: &[PreparedSkillInvocation],
) -> StoreResult<()> {
    delete_session_skill_invocations_tx(&mut *conn, session_id).await?;
    insert_turn_skill_invocations_tx(&mut *conn, rows).await?;
    Ok(())
}

/// Replaces invocations for a session while preserving rows belonging to `preserve_turn_indices`
/// (used when `force_reparse` keeps existing tail turns for an identical `source_fingerprint`).
pub(crate) async fn replace_session_skill_invocations_except_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: SessionIdBytes,
    preserve_turn_indices: &[i64],
    rows: &[PreparedSkillInvocation],
) -> StoreResult<()> {
    if preserve_turn_indices.is_empty() {
        return replace_session_skill_invocations_tx(&mut *conn, session_id, rows).await;
    }
    let preserve_json =
        serde_json::to_string(preserve_turn_indices).map_err(StoreError::external)?;
    sqlx::query(
        "DELETE FROM conversation_skill_invocations \
         WHERE session_id = ?1 AND turn_index NOT IN (SELECT value FROM json_each(?2))",
    )
    .bind(session_id.as_slice())
    .bind(&preserve_json)
    .execute(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    let filtered: Vec<PreparedSkillInvocation> = rows
        .iter()
        .filter(|row| !preserve_turn_indices.contains(&row.turn_index))
        .cloned()
        .collect();
    insert_turn_skill_invocations_tx(&mut *conn, &filtered).await?;
    Ok(())
}

fn decode_invocation_row(
    canonical_session_id: &str,
    row: &sqlx::sqlite::SqliteRow,
) -> StoreResult<ConversationSkillInvocation> {
    Ok(ConversationSkillInvocation {
        session_id: canonical_session_id.to_string(),
        turn_index: row.try_get("turn_index").map_err(StoreError::external)?,
        occurrence_index: row
            .try_get("occurrence_index")
            .map_err(StoreError::external)?,
        char_start: row.try_get("char_start").map_err(StoreError::external)?,
        char_end: row.try_get("char_end").map_err(StoreError::external)?,
        skill_slug: row.try_get("skill_slug").map_err(StoreError::external)?,
        syntax_kind: row.try_get("syntax_kind").map_err(StoreError::external)?,
        raw_token: row.try_get("raw_token").map_err(StoreError::external)?,
        raw_skill_path: row
            .try_get("raw_skill_path")
            .map_err(StoreError::external)?,
    })
}

pub(crate) async fn list_session_skill_invocations_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: SessionIdBytes,
    canonical_session_id: &str,
) -> StoreResult<Vec<ConversationSkillInvocation>> {
    let rows = sqlx::query(
        "SELECT turn_index, occurrence_index, char_start, char_end, \
                skill_slug, syntax_kind, raw_token, raw_skill_path \
         FROM conversation_skill_invocations \
         WHERE session_id = ?1 \
         ORDER BY turn_index ASC, occurrence_index ASC",
    )
    .bind(session_id.as_slice())
    .fetch_all(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    rows.iter()
        .map(|row| decode_invocation_row(canonical_session_id, row))
        .collect()
}

pub(crate) async fn list_session_skill_invocations_sqlx(
    pool: &SqlitePool,
    canonical_session_id: &str,
) -> StoreResult<Vec<ConversationSkillInvocation>> {
    let Some((sid_bytes, _)) = parse_canonical_session_id_parts(canonical_session_id) else {
        return Ok(Vec::new());
    };
    let rows = sqlx::query(
        "SELECT turn_index, occurrence_index, char_start, char_end, \
                skill_slug, syntax_kind, raw_token, raw_skill_path \
         FROM conversation_skill_invocations \
         WHERE session_id = ?1 \
         ORDER BY turn_index ASC, occurrence_index ASC",
    )
    .bind(sid_bytes.as_slice())
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    rows.iter()
        .map(|row| decode_invocation_row(canonical_session_id, row))
        .collect()
}

/// Loads persisted Skill invocations strictly for the requested `turn_indices`.
pub(crate) async fn list_session_skill_invocations_for_turns_sqlx(
    pool: &SqlitePool,
    canonical_session_id: &str,
    turn_indices: &[i64],
) -> StoreResult<Vec<ConversationSkillInvocation>> {
    if turn_indices.is_empty() {
        return Ok(Vec::new());
    }
    let Some((sid_bytes, _)) = parse_canonical_session_id_parts(canonical_session_id) else {
        return Ok(Vec::new());
    };
    let turns_json = serde_json::to_string(turn_indices).map_err(StoreError::external)?;
    let rows = sqlx::query(
        "SELECT turn_index, occurrence_index, char_start, char_end, \
                skill_slug, syntax_kind, raw_token, raw_skill_path \
         FROM conversation_skill_invocations \
         WHERE session_id = ?1 \
           AND turn_index IN (SELECT value FROM json_each(?2)) \
         ORDER BY turn_index ASC, occurrence_index ASC",
    )
    .bind(sid_bytes.as_slice())
    .bind(&turns_json)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    rows.iter()
        .map(|row| decode_invocation_row(canonical_session_id, row))
        .collect()
}

pub(crate) async fn load_session_adapter_and_visibility_sqlx(
    pool: &SqlitePool,
    session_id: SessionIdBytes,
) -> StoreResult<Option<(String, bool)>> {
    let row = sqlx::query(
        "SELECT adapter_id, user_visible FROM conversation_sessions WHERE session_id = ?1",
    )
    .bind(session_id.as_slice())
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?;
    let Some(row) = row else {
        return Ok(None);
    };
    let adapter_id: String = row.try_get("adapter_id").map_err(StoreError::external)?;
    let user_visible: i64 = row.try_get("user_visible").map_err(StoreError::external)?;
    Ok(Some((adapter_id, user_visible != 0)))
}

#[derive(Debug, Clone)]
pub(crate) struct VisibleHumanSkillInvocationFactRow {
    pub session_id_bytes: SessionIdBytes,
    pub id_hash_tail: crate::model::id::SessionIdTail,
    pub adapter_id: String,
    pub session_title: String,
    pub project_path: Option<String>,
    pub session_updated_at: String,
    pub turn_index: i64,
    pub turn_started_at: String,
    pub skill_slug: String,
    pub raw_skill_path: Option<String>,
}

/// Loads raw invocation facts across visible main sessions (including rescued `missing = 1`
/// sessions whose local logs were deleted) and eligible human turns.
pub(crate) async fn list_visible_human_skill_invocation_facts_sqlx(
    pool: &SqlitePool,
    slug_filter: Option<&[String]>,
) -> StoreResult<Vec<VisibleHumanSkillInvocationFactRow>> {
    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
        "SELECT csi.session_id, s.id_hash_tail, s.adapter_id, s.title, s.project_path, \
                COALESCE(s.updated_at, s.imported_at) AS session_updated_at, \
                csi.turn_index, COALESCE(t.started_at, t.imported_at) AS turn_started_at, \
                csi.skill_slug, csi.raw_skill_path \
         FROM conversation_skill_invocations csi \
         INNER JOIN conversation_sessions s ON s.session_id = csi.session_id \
         INNER JOIN conversation_turns t \
           ON t.session_id = csi.session_id AND t.turn_index = csi.turn_index \
         WHERE s.user_visible = 1 \
           AND COALESCE(t.prompt_kind, '') <> 'system' \
           AND (t.turn_kind IS NULL OR t.turn_kind NOT IN ('subagent', 'agent')) ",
    );
    if let Some(slugs) = slug_filter {
        if slugs.is_empty() {
            return Ok(Vec::new());
        }
        let json = serde_json::to_string(slugs).unwrap_or_else(|_| "[]".to_string());
        qb.push("AND csi.skill_slug IN (SELECT value FROM json_each(")
            .push_bind(json)
            .push(")) ");
    }
    qb.push(
        "ORDER BY COALESCE(s.updated_at, s.imported_at) DESC, csi.turn_index ASC, csi.occurrence_index ASC",
    );

    let rows = qb
        .build()
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let Ok(session_id_bytes) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
            continue;
        };
        let Ok(id_hash_tail) = crate::model::id::SessionIdTail::try_from(tail_vec.as_slice())
        else {
            continue;
        };
        out.push(VisibleHumanSkillInvocationFactRow {
            session_id_bytes,
            id_hash_tail,
            adapter_id: row.try_get("adapter_id").map_err(StoreError::external)?,
            session_title: row.try_get("title").map_err(StoreError::external)?,
            project_path: row.try_get("project_path").map_err(StoreError::external)?,
            session_updated_at: row
                .try_get("session_updated_at")
                .map_err(StoreError::external)?,
            turn_index: row.try_get("turn_index").map_err(StoreError::external)?,
            turn_started_at: row
                .try_get("turn_started_at")
                .map_err(StoreError::external)?,
            skill_slug: row.try_get("skill_slug").map_err(StoreError::external)?,
            raw_skill_path: row
                .try_get("raw_skill_path")
                .map_err(StoreError::external)?,
        });
    }
    Ok(out)
}

/// Decodes prompt previews strictly for the requested paginated `(session_id, turn_index)` keys.
pub(crate) async fn load_turn_prompt_previews_sqlx(
    pool: &SqlitePool,
    keys: &[(SessionIdBytes, i64)],
) -> StoreResult<std::collections::HashMap<(SessionIdBytes, i64), String>> {
    let mut previews = std::collections::HashMap::new();
    if keys.is_empty() {
        return Ok(previews);
    }
    for chunk in keys.chunks(200) {
        let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT session_id, turn_index, codec, qa_blob FROM conversation_turn_qa WHERE ",
        );
        let mut sep = qb.separated(" OR ");
        for (sid, turn_index) in chunk {
            sep.push("(session_id = ")
                .push_bind_unseparated(sid.as_slice())
                .push_unseparated(" AND turn_index = ")
                .push_bind_unseparated(*turn_index)
                .push_unseparated(")");
        }
        let rows = qb
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?;
        for row in rows {
            let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
            let Ok(sid) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
                continue;
            };
            let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
            let qa = crate::storage::three_tier::decode_turn_qa_row(&row)?;
            previews.insert((sid, turn_index), qa.p);
        }
    }
    Ok(previews)
}

#[cfg(test)]
#[path = "skill_invocations_tests.rs"]
mod tests;
