use chrono::Utc;
use sqlx::SqlitePool;

use crate::backend::{
    domain::{
        MemoryRecallSessionStatus, MemoryRecallStructuredOutput, MemoryRecallTurn,
        MemoryRecallTurnStatus,
    },
    store::{StoreError, StoreResult},
};

use super::sessions::SessionGateRow;

#[derive(Debug, sqlx::FromRow)]
pub(super) struct MemoryRecallTurnRow {
    pub(super) id: String,
    pub(super) session_id: String,
    pub(super) sequence: i64,
    pub(super) conversation_session_id: String,
    pub(super) conversation_turn_id: String,
    pub(super) status: String,
    pub(super) structured_output_json: Option<String>,
    pub(super) last_error: Option<String>,
    pub(super) created_at: String,
    pub(super) updated_at: String,
    pub(super) user_text: String,
}

#[derive(Debug, sqlx::FromRow)]
pub(super) struct RecoveryTurnRow {
    pub(super) id: String,
    pub(super) status: String,
}

async fn resolve_recall_turn_prompt(pool: &SqlitePool, conversation_turn_id: &str) -> String {
    use crate::backend::domain::ConversationRecordKind;
    use crate::backend::store::conversations::three_tier::{
        decode_turn_qa_row, resolve_turn_id_by_key_sqlx,
    };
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

pub async fn load_memory_recall_turn_sqlx(
    pool: &SqlitePool,
    turn_id: &str,
) -> StoreResult<Option<MemoryRecallTurn>> {
    let Some(mut row) = sqlx::query_as::<_, MemoryRecallTurnRow>(
        r#"
        SELECT r.id, r.session_id, r.sequence, r.conversation_session_id,
               r.conversation_turn_id, r.status, r.structured_output_json,
               r.last_error, r.created_at, r.updated_at, '' AS user_text
        FROM memory_recall_turns r
        WHERE r.id = ?1
        "#,
    )
    .bind(turn_id)
    .fetch_optional(pool)
    .await
    .map_err(StoreError::external)?
    else {
        return Ok(None);
    };
    row.user_text = resolve_recall_turn_prompt(pool, &row.conversation_turn_id).await;
    Ok(Some(map_turn(row)?))
}

pub async fn load_memory_recall_turns_sqlx(
    pool: &SqlitePool,
    session_id: &str,
) -> StoreResult<Vec<MemoryRecallTurn>> {
    let rows = sqlx::query_as::<_, MemoryRecallTurnRow>(
        r#"
        SELECT r.id, r.session_id, r.sequence, r.conversation_session_id,
               r.conversation_turn_id, r.status, r.structured_output_json,
               r.last_error, r.created_at, r.updated_at, '' AS user_text
        FROM memory_recall_turns r
        WHERE r.session_id = ?1
        ORDER BY r.sequence ASC
        "#,
    )
    .bind(session_id)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        row.user_text = resolve_recall_turn_prompt(pool, &row.conversation_turn_id).await;
        out.push(map_turn(row)?);
    }
    Ok(out)
}

pub async fn list_memory_recall_turns_for_recovery_sqlx(
    pool: &SqlitePool,
) -> StoreResult<Vec<(String, MemoryRecallTurnStatus)>> {
    let rows = sqlx::query_as::<_, RecoveryTurnRow>(
        "SELECT id, status FROM memory_recall_turns WHERE status IN ('queued', 'running') ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    rows.into_iter()
        .map(|row| {
            let status = decode_turn_status(&row.status)?;
            Ok((row.id, status))
        })
        .collect()
}

pub async fn create_memory_recall_turn_sqlx(
    pool: &SqlitePool,
    turn: &MemoryRecallTurn,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let session = sqlx::query_as::<_, SessionGateRow>(
        "SELECT status, turn_count, active_turn_id FROM memory_recall_sessions WHERE id = ?1",
    )
    .bind(&turn.session_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(StoreError::external)?
    .ok_or_else(|| {
        StoreError::NotFound(format!("Recall session not found: {}", turn.session_id))
    })?;
    if session.status != MemoryRecallSessionStatus::Active.as_str() {
        return Err(StoreError::Conflict(format!(
            "Recall session is not active: {}",
            session.status
        )));
    }
    if session.active_turn_id.is_some() {
        return Err(StoreError::Conflict(
            "Recall session already has an active turn".to_string(),
        ));
    }
    if turn.sequence != session.turn_count {
        return Err(StoreError::Conflict(
            "Recall turn sequence is stale".to_string(),
        ));
    }
    sqlx::query(
        r#"
        INSERT INTO memory_recall_turns (
            id, session_id, sequence, conversation_session_id,
            conversation_turn_id, status, structured_output_json, last_error,
            created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, NULL, ?7, ?7)
        "#,
    )
    .bind(&turn.id)
    .bind(&turn.session_id)
    .bind(turn.sequence)
    .bind(&turn.conversation_session_id)
    .bind(&turn.conversation_turn_id)
    .bind(MemoryRecallTurnStatus::Queued.as_str())
    .bind(&now)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    sqlx::query(
        "UPDATE memory_recall_sessions SET turn_count = turn_count + 1, active_turn_id = ?1, updated_at = ?2 WHERE id = ?3",
    )
    .bind(&turn.id)
    .bind(&now)
    .bind(&turn.session_id)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

pub async fn mark_memory_recall_turn_running_sqlx(
    pool: &SqlitePool,
    turn_id: &str,
) -> StoreResult<()> {
    update_turn_status_sqlx(pool, turn_id, MemoryRecallTurnStatus::Running, None).await
}

pub async fn complete_memory_recall_turn_sqlx(
    pool: &SqlitePool,
    turn_id: &str,
    output: &MemoryRecallStructuredOutput,
) -> StoreResult<()> {
    let output_json = serde_json::to_string(output).map_err(StoreError::external)?;
    let now = Utc::now().to_rfc3339();
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let session_id: String =
        sqlx::query_scalar("SELECT session_id FROM memory_recall_turns WHERE id = ?1")
            .bind(turn_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(StoreError::external)?
            .ok_or_else(|| StoreError::NotFound(format!("Recall turn not found: {turn_id}")))?;
    let result = sqlx::query(
        "UPDATE memory_recall_turns SET status = ?1, structured_output_json = ?2, last_error = NULL, updated_at = ?3 WHERE id = ?4 AND status IN ('queued', 'running')",
    )
    .bind(MemoryRecallTurnStatus::Completed.as_str())
    .bind(output_json)
    .bind(&now)
    .bind(turn_id)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    if result.rows_affected() != 1 {
        return Err(StoreError::Conflict(
            "Recall turn is no longer running".to_string(),
        ));
    }
    sqlx::query(
        "UPDATE memory_recall_sessions SET status = 'active', active_turn_id = NULL, last_error = NULL, updated_at = ?1 WHERE id = ?2 AND active_turn_id = ?3",
    )
    .bind(&now)
    .bind(&session_id)
    .bind(turn_id)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

pub async fn fail_memory_recall_turn_sqlx(
    pool: &SqlitePool,
    turn_id: &str,
    status: MemoryRecallTurnStatus,
    error: &str,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = crate::backend::store::begin_immediate(pool).await?;
    let session_id: Option<String> =
        sqlx::query_scalar("SELECT session_id FROM memory_recall_turns WHERE id = ?1")
            .bind(turn_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(StoreError::external)?;
    let Some(session_id) = session_id else {
        return Err(StoreError::NotFound(format!(
            "Recall turn not found: {turn_id}"
        )));
    };
    let result = sqlx::query(
        "UPDATE memory_recall_turns SET status = ?1, last_error = ?2, updated_at = ?3 WHERE id = ?4 AND status IN ('queued', 'running')",
    )
    .bind(status.as_str())
    .bind(error)
    .bind(&now)
    .bind(turn_id)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    if result.rows_affected() == 0 {
        tx.commit().await.map_err(StoreError::external)?;
        return Ok(());
    }
    sqlx::query(
        "UPDATE memory_recall_sessions SET status = 'active', active_turn_id = NULL, last_error = ?1, updated_at = ?2 WHERE id = ?3 AND active_turn_id = ?4",
    )
    .bind(error)
    .bind(&now)
    .bind(&session_id)
    .bind(turn_id)
    .execute(&mut *tx)
    .await
    .map_err(StoreError::external)?;
    tx.commit().await.map_err(StoreError::external)
}

pub async fn retry_memory_recall_turn_sqlx(pool: &SqlitePool, turn_id: &str) -> StoreResult<bool> {
    let result = sqlx::query(
        "UPDATE memory_recall_turns SET status = 'queued', structured_output_json = NULL, last_error = NULL, updated_at = ?1 WHERE id = ?2 AND status IN ('failed', 'resume_unavailable')",
    )
    .bind(Utc::now().to_rfc3339())
    .bind(turn_id)
    .execute(pool)
    .await
    .map_err(StoreError::external)?;
    if result.rows_affected() != 1 {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE memory_recall_sessions SET status = 'active', active_turn_id = ?1, last_error = NULL, updated_at = ?2 WHERE id = (SELECT session_id FROM memory_recall_turns WHERE id = ?1)",
    )
    .bind(turn_id)
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await
    .map_err(StoreError::external)?;
    Ok(true)
}

async fn update_turn_status_sqlx(
    pool: &SqlitePool,
    turn_id: &str,
    status: MemoryRecallTurnStatus,
    error: Option<&str>,
) -> StoreResult<()> {
    let result = sqlx::query(
        "UPDATE memory_recall_turns SET status = ?1, last_error = ?2, updated_at = ?3 WHERE id = ?4 AND status = 'queued'",
    )
    .bind(status.as_str())
    .bind(error)
    .bind(Utc::now().to_rfc3339())
    .bind(turn_id)
    .execute(pool)
    .await
    .map_err(StoreError::external)?;
    if result.rows_affected() != 1 {
        return Err(StoreError::Conflict(
            "Recall turn is no longer queued".to_string(),
        ));
    }
    Ok(())
}

fn map_turn(row: MemoryRecallTurnRow) -> StoreResult<MemoryRecallTurn> {
    let structured_output = row
        .structured_output_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(StoreError::external)?;
    Ok(MemoryRecallTurn {
        id: row.id,
        session_id: row.session_id,
        sequence: row.sequence,
        conversation_session_id: row.conversation_session_id,
        conversation_turn_id: row.conversation_turn_id,
        status: decode_turn_status(&row.status)?,
        user_text: row.user_text,
        structured_output,
        last_error: row.last_error,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

pub(super) fn decode_turn_status(value: &str) -> StoreResult<MemoryRecallTurnStatus> {
    match value {
        "queued" => Ok(MemoryRecallTurnStatus::Queued),
        "running" => Ok(MemoryRecallTurnStatus::Running),
        "completed" => Ok(MemoryRecallTurnStatus::Completed),
        "failed" => Ok(MemoryRecallTurnStatus::Failed),
        "cancelled" => Ok(MemoryRecallTurnStatus::Cancelled),
        "resume_unavailable" => Ok(MemoryRecallTurnStatus::ResumeUnavailable),
        other => Err(StoreError::External(format!(
            "invalid Recall turn status: {other}"
        ))),
    }
}
