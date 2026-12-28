//! SQLite repository for the 5 neutral `capability_*` orchestration tables (ADR-0031 T07).
//!
//! Contract invariants:
//! - Bare `*_tx` functions take `&mut SqliteConnection` and NEVER bump `state_revisions`.
//! - Transactional service functions open `BEGIN IMMEDIATE`, call `*_tx`, and bump
//!   `StateDomain::Orchestration` inside the same transaction exactly once per mutation.

use asset_core::contracts::{AppError, AppResult, StateDomain};
use asset_core::db::{begin_immediate, bump_state_revision_sqlx};
use chrono::Utc;
use sqlx::{sqlite::SqliteRow, Row, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::runs::state_machine::{ensure_run_transition, ensure_task_transition, is_run_terminal};
use crate::runs::types::{
    CapabilityRunAttemptRecord, CapabilityRunDetail, CapabilityRunGateRecord, CapabilityRunRecord,
    CapabilityRunTaskRecord, GateDecideParams, GateDecisionOutcome, GateListParams, GateStatus,
    RunListParams, RunStatus, RunTaskStatus, RunTriggerKind,
};

#[derive(Clone, Debug)]
pub struct NewRunInput<'a> {
    pub id: Option<&'a str>,
    pub capability_id: &'a str,
    pub trigger_kind: RunTriggerKind,
    pub provider_instance_id: Option<&'a str>,
    pub model_id: Option<&'a str>,
    pub summary_json: serde_json::Value,
}

#[derive(Clone, Debug)]
pub struct NewRunTaskInput<'a> {
    pub id: Option<&'a str>,
    pub run_id: &'a str,
    pub task_key: &'a str,
    pub ordinal: i64,
    pub cursor_json: Option<serde_json::Value>,
    pub payload_json: serde_json::Value,
}

#[derive(Clone, Debug)]
pub struct NewRunAttemptInput<'a> {
    pub run_id: &'a str,
    pub task_id: Option<&'a str>,
    pub attempt_no: i64,
    pub provider_instance_id: Option<&'a str>,
    pub model_id: Option<&'a str>,
    pub structured_output_mode: Option<&'a str>,
    pub stop_reason: Option<&'a str>,
    pub repair_count: i64,
    pub elapsed_ms: Option<i64>,
    pub usage_json: Option<serde_json::Value>,
    pub error_code: Option<&'a str>,
    pub error_message: Option<&'a str>,
}

#[derive(Clone, Debug)]
pub struct NewRunGateInput<'a> {
    pub run_id: &'a str,
    pub task_id: Option<&'a str>,
    pub gate_kind: &'a str,
    pub proposal_json: serde_json::Value,
    pub idempotency_key: &'a str,
}

fn db_err(error: impl std::fmt::Display) -> AppError {
    AppError::External(format!("orchestration DB error: {error}"))
}

fn parse_json(raw: &str) -> serde_json::Value {
    serde_json::from_str(raw).unwrap_or_else(|_| serde_json::json!({}))
}

fn decode_run_row(row: &SqliteRow) -> AppResult<CapabilityRunRecord> {
    let status_raw: String = row.try_get("status").map_err(db_err)?;
    let trigger_raw: String = row.try_get("trigger_kind").map_err(db_err)?;
    let summary_raw: String = row.try_get("summary_json").map_err(db_err)?;
    Ok(CapabilityRunRecord {
        id: row.try_get("id").map_err(db_err)?,
        capability_id: row.try_get("capability_id").map_err(db_err)?,
        status: RunStatus::parse(&status_raw)
            .ok_or_else(|| AppError::External(format!("unknown run status '{status_raw}'")))?,
        trigger_kind: RunTriggerKind::parse(&trigger_raw)
            .ok_or_else(|| AppError::External(format!("unknown trigger_kind '{trigger_raw}'")))?,
        provider_instance_id: row.try_get("provider_instance_id").map_err(db_err)?,
        model_id: row.try_get("model_id").map_err(db_err)?,
        summary_json: parse_json(&summary_raw),
        error_code: row.try_get("error_code").map_err(db_err)?,
        error_message: row.try_get("error_message").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
        updated_at: row.try_get("updated_at").map_err(db_err)?,
        finished_at: row.try_get("finished_at").map_err(db_err)?,
    })
}

fn decode_task_row(row: &SqliteRow) -> AppResult<CapabilityRunTaskRecord> {
    let status_raw: String = row.try_get("status").map_err(db_err)?;
    let cursor_raw: Option<String> = row.try_get("cursor_json").map_err(db_err)?;
    let payload_raw: String = row.try_get("payload_json").map_err(db_err)?;
    Ok(CapabilityRunTaskRecord {
        id: row.try_get("id").map_err(db_err)?,
        run_id: row.try_get("run_id").map_err(db_err)?,
        task_key: row.try_get("task_key").map_err(db_err)?,
        ordinal: row.try_get("ordinal").map_err(db_err)?,
        status: RunTaskStatus::parse(&status_raw)
            .ok_or_else(|| AppError::External(format!("unknown run task status '{status_raw}'")))?,
        cursor_json: cursor_raw.as_deref().map(parse_json),
        payload_json: parse_json(&payload_raw),
        error_code: row.try_get("error_code").map_err(db_err)?,
        error_message: row.try_get("error_message").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
        updated_at: row.try_get("updated_at").map_err(db_err)?,
    })
}

fn decode_attempt_row(row: &SqliteRow) -> AppResult<CapabilityRunAttemptRecord> {
    let usage_raw: Option<String> = row.try_get("usage_json").map_err(db_err)?;
    Ok(CapabilityRunAttemptRecord {
        id: row.try_get("id").map_err(db_err)?,
        run_id: row.try_get("run_id").map_err(db_err)?,
        task_id: row.try_get("task_id").map_err(db_err)?,
        attempt_no: row.try_get("attempt_no").map_err(db_err)?,
        provider_instance_id: row.try_get("provider_instance_id").map_err(db_err)?,
        model_id: row.try_get("model_id").map_err(db_err)?,
        structured_output_mode: row.try_get("structured_output_mode").map_err(db_err)?,
        stop_reason: row.try_get("stop_reason").map_err(db_err)?,
        repair_count: row.try_get("repair_count").map_err(db_err)?,
        elapsed_ms: row.try_get("elapsed_ms").map_err(db_err)?,
        usage_json: usage_raw.as_deref().map(parse_json),
        error_code: row.try_get("error_code").map_err(db_err)?,
        error_message: row.try_get("error_message").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
    })
}

fn decode_gate_row(row: &SqliteRow) -> AppResult<CapabilityRunGateRecord> {
    let status_raw: String = row.try_get("status").map_err(db_err)?;
    let proposal_raw: String = row.try_get("proposal_json").map_err(db_err)?;
    Ok(CapabilityRunGateRecord {
        id: row.try_get("id").map_err(db_err)?,
        run_id: row.try_get("run_id").map_err(db_err)?,
        task_id: row.try_get("task_id").map_err(db_err)?,
        gate_kind: row.try_get("gate_kind").map_err(db_err)?,
        status: GateStatus::parse(&status_raw)
            .ok_or_else(|| AppError::External(format!("unknown gate status '{status_raw}'")))?,
        proposal_json: parse_json(&proposal_raw),
        decision_note: row.try_get("decision_note").map_err(db_err)?,
        idempotency_key: row.try_get("idempotency_key").map_err(db_err)?,
        decided_at: row.try_get("decided_at").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
    })
}

// ---------------------------------------------------------------------------
// Pure `*_tx` primitives (ZERO state_revisions bumps inside `*_tx`)
// ---------------------------------------------------------------------------

pub async fn insert_run_tx(
    conn: &mut SqliteConnection,
    input: &NewRunInput<'_>,
) -> AppResult<CapabilityRunRecord> {
    let id = input
        .id
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("run-{}", Uuid::new_v4().simple()));
    let now = Utc::now().to_rfc3339();
    let summary_text = serde_json::to_string(&input.summary_json).map_err(db_err)?;
    sqlx::query(
        "INSERT INTO capability_runs (id, capability_id, status, trigger_kind, provider_instance_id, model_id, summary_json, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
    )
    .bind(&id)
    .bind(input.capability_id)
    .bind(RunStatus::Queued.as_str())
    .bind(input.trigger_kind.as_str())
    .bind(input.provider_instance_id)
    .bind(input.model_id)
    .bind(&summary_text)
    .bind(&now)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    Ok(CapabilityRunRecord {
        id,
        capability_id: input.capability_id.to_string(),
        status: RunStatus::Queued,
        trigger_kind: input.trigger_kind,
        provider_instance_id: input.provider_instance_id.map(ToOwned::to_owned),
        model_id: input.model_id.map(ToOwned::to_owned),
        summary_json: input.summary_json.clone(),
        error_code: None,
        error_message: None,
        created_at: now.clone(),
        updated_at: now,
        finished_at: None,
    })
}

pub async fn update_run_status_tx(
    conn: &mut SqliteConnection,
    run_id: &str,
    next_status: RunStatus,
    summary_json: Option<&serde_json::Value>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> AppResult<CapabilityRunRecord> {
    let row = sqlx::query("SELECT * FROM capability_runs WHERE id = ?1")
        .bind(run_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("capability run not found: {run_id}")))?;
    let current = decode_run_row(&row)?;
    ensure_run_transition(current.status, next_status)?;

    let now = Utc::now().to_rfc3339();
    let finished_at = is_run_terminal(next_status).then(|| now.clone());
    let next_summary = summary_json
        .map(serde_json::to_string)
        .transpose()
        .map_err(db_err)?
        .unwrap_or_else(|| serde_json::to_string(&current.summary_json).unwrap_or_default());

    sqlx::query(
        "UPDATE capability_runs \
         SET status = ?1, summary_json = ?2, error_code = ?3, error_message = ?4, updated_at = ?5, finished_at = COALESCE(?6, finished_at) \
         WHERE id = ?7",
    )
    .bind(next_status.as_str())
    .bind(&next_summary)
    .bind(error_code)
    .bind(error_message)
    .bind(&now)
    .bind(finished_at.as_deref())
    .bind(run_id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    let updated = sqlx::query("SELECT * FROM capability_runs WHERE id = ?1")
        .bind(run_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    decode_run_row(&updated)
}

pub async fn insert_run_task_tx(
    conn: &mut SqliteConnection,
    input: &NewRunTaskInput<'_>,
) -> AppResult<CapabilityRunTaskRecord> {
    let id = input
        .id
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("rtask-{}", Uuid::new_v4().simple()));
    let now = Utc::now().to_rfc3339();
    let cursor_text = input
        .cursor_json
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(db_err)?;
    let payload_text = serde_json::to_string(&input.payload_json).map_err(db_err)?;
    sqlx::query(
        "INSERT INTO capability_run_tasks (id, run_id, task_key, ordinal, status, cursor_json, payload_json, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
    )
    .bind(&id)
    .bind(input.run_id)
    .bind(input.task_key)
    .bind(input.ordinal)
    .bind(RunTaskStatus::Pending.as_str())
    .bind(cursor_text.as_deref())
    .bind(&payload_text)
    .bind(&now)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    Ok(CapabilityRunTaskRecord {
        id,
        run_id: input.run_id.to_string(),
        task_key: input.task_key.to_string(),
        ordinal: input.ordinal,
        status: RunTaskStatus::Pending,
        cursor_json: input.cursor_json.clone(),
        payload_json: input.payload_json.clone(),
        error_code: None,
        error_message: None,
        created_at: now.clone(),
        updated_at: now,
    })
}

pub async fn update_run_task_status_tx(
    conn: &mut SqliteConnection,
    task_id: &str,
    next_status: RunTaskStatus,
    cursor_json: Option<&serde_json::Value>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> AppResult<CapabilityRunTaskRecord> {
    let row = sqlx::query("SELECT * FROM capability_run_tasks WHERE id = ?1")
        .bind(task_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("capability run task not found: {task_id}")))?;
    let current = decode_task_row(&row)?;
    ensure_task_transition(current.status, next_status)?;

    let now = Utc::now().to_rfc3339();
    let next_cursor = match cursor_json {
        Some(value) => Some(serde_json::to_string(value).map_err(db_err)?),
        None => current
            .cursor_json
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(db_err)?,
    };

    sqlx::query(
        "UPDATE capability_run_tasks \
         SET status = ?1, cursor_json = ?2, error_code = ?3, error_message = ?4, updated_at = ?5 \
         WHERE id = ?6",
    )
    .bind(next_status.as_str())
    .bind(next_cursor.as_deref())
    .bind(error_code)
    .bind(error_message)
    .bind(&now)
    .bind(task_id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    let updated = sqlx::query("SELECT * FROM capability_run_tasks WHERE id = ?1")
        .bind(task_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    decode_task_row(&updated)
}

pub async fn insert_run_attempt_tx(
    conn: &mut SqliteConnection,
    input: &NewRunAttemptInput<'_>,
) -> AppResult<CapabilityRunAttemptRecord> {
    let id = format!("ratt-{}", Uuid::new_v4().simple());
    let now = Utc::now().to_rfc3339();
    let usage_text = input
        .usage_json
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(db_err)?;
    sqlx::query(
        "INSERT INTO capability_run_attempts (id, run_id, task_id, attempt_no, provider_instance_id, model_id, structured_output_mode, stop_reason, repair_count, elapsed_ms, usage_json, error_code, error_message, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
    )
    .bind(&id)
    .bind(input.run_id)
    .bind(input.task_id)
    .bind(input.attempt_no)
    .bind(input.provider_instance_id)
    .bind(input.model_id)
    .bind(input.structured_output_mode)
    .bind(input.stop_reason)
    .bind(input.repair_count)
    .bind(input.elapsed_ms)
    .bind(usage_text.as_deref())
    .bind(input.error_code)
    .bind(input.error_message)
    .bind(&now)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    Ok(CapabilityRunAttemptRecord {
        id,
        run_id: input.run_id.to_string(),
        task_id: input.task_id.map(ToOwned::to_owned),
        attempt_no: input.attempt_no,
        provider_instance_id: input.provider_instance_id.map(ToOwned::to_owned),
        model_id: input.model_id.map(ToOwned::to_owned),
        structured_output_mode: input.structured_output_mode.map(ToOwned::to_owned),
        stop_reason: input.stop_reason.map(ToOwned::to_owned),
        repair_count: input.repair_count,
        elapsed_ms: input.elapsed_ms,
        usage_json: input.usage_json.clone(),
        error_code: input.error_code.map(ToOwned::to_owned),
        error_message: input.error_message.map(ToOwned::to_owned),
        created_at: now,
    })
}

pub async fn insert_run_gate_tx(
    conn: &mut SqliteConnection,
    input: &NewRunGateInput<'_>,
) -> AppResult<(CapabilityRunGateRecord, bool)> {
    if let Some(existing) =
        sqlx::query("SELECT * FROM capability_run_gates WHERE idempotency_key = ?1")
            .bind(input.idempotency_key)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_err)?
    {
        return decode_gate_row(&existing).map(|row| (row, false));
    }

    let id = format!("gate-{}", Uuid::new_v4().simple());
    let now = Utc::now().to_rfc3339();
    let proposal_text = serde_json::to_string(&input.proposal_json).map_err(db_err)?;
    sqlx::query(
        "INSERT INTO capability_run_gates (id, run_id, task_id, gate_kind, status, proposal_json, idempotency_key, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )
    .bind(&id)
    .bind(input.run_id)
    .bind(input.task_id)
    .bind(input.gate_kind)
    .bind(GateStatus::Pending.as_str())
    .bind(&proposal_text)
    .bind(input.idempotency_key)
    .bind(&now)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    Ok((
        CapabilityRunGateRecord {
            id,
            run_id: input.run_id.to_string(),
            task_id: input.task_id.map(ToOwned::to_owned),
            gate_kind: input.gate_kind.to_string(),
            status: GateStatus::Pending,
            proposal_json: input.proposal_json.clone(),
            decision_note: None,
            idempotency_key: input.idempotency_key.to_string(),
            decided_at: None,
            created_at: now,
        },
        true,
    ))
}

pub async fn update_gate_decision_tx(
    conn: &mut SqliteConnection,
    params: &GateDecideParams,
) -> AppResult<GateDecisionOutcome> {
    let row = sqlx::query("SELECT * FROM capability_run_gates WHERE id = ?1")
        .bind(&params.gate_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            AppError::NotFound(format!("capability run gate not found: {}", params.gate_id))
        })?;
    let current = decode_gate_row(&row)?;
    let target = params.decision.target_status();

    if current.status == target {
        return Ok(GateDecisionOutcome {
            gate: current,
            idempotent_replay: true,
        });
    }
    if current.status != GateStatus::Pending {
        return Err(AppError::Conflict(format!(
            "gate '{}' already in terminal status '{}', cannot transition to '{}'",
            current.id,
            current.status.as_str(),
            target.as_str()
        )));
    }

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE capability_run_gates SET status = ?1, decision_note = ?2, decided_at = ?3 WHERE id = ?4",
    )
    .bind(target.as_str())
    .bind(params.note.as_deref())
    .bind(&now)
    .bind(&params.gate_id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;

    let updated = sqlx::query("SELECT * FROM capability_run_gates WHERE id = ?1")
        .bind(&params.gate_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    Ok(GateDecisionOutcome {
        gate: decode_gate_row(&updated)?,
        idempotent_replay: false,
    })
}

// ---------------------------------------------------------------------------
// Transactional service operations (`BEGIN IMMEDIATE` + `StateDomain::Orchestration`)
// ---------------------------------------------------------------------------

pub async fn create_run(
    pool: &SqlitePool,
    input: &NewRunInput<'_>,
) -> AppResult<CapabilityRunRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let run = insert_run_tx(&mut tx, input).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(run)
}

pub async fn transition_run(
    pool: &SqlitePool,
    run_id: &str,
    next_status: RunStatus,
    summary_json: Option<&serde_json::Value>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> AppResult<CapabilityRunRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let run = update_run_status_tx(
        &mut tx,
        run_id,
        next_status,
        summary_json,
        error_code,
        error_message,
    )
    .await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(run)
}

pub async fn create_run_task(
    pool: &SqlitePool,
    input: &NewRunTaskInput<'_>,
) -> AppResult<CapabilityRunTaskRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let task = insert_run_task_tx(&mut tx, input).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(task)
}

pub async fn transition_run_task(
    pool: &SqlitePool,
    task_id: &str,
    next_status: RunTaskStatus,
    cursor_json: Option<&serde_json::Value>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> AppResult<CapabilityRunTaskRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let task = update_run_task_status_tx(
        &mut tx,
        task_id,
        next_status,
        cursor_json,
        error_code,
        error_message,
    )
    .await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(task)
}

pub async fn record_run_attempt(
    pool: &SqlitePool,
    input: &NewRunAttemptInput<'_>,
) -> AppResult<CapabilityRunAttemptRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let attempt = insert_run_attempt_tx(&mut tx, input).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(attempt)
}

pub async fn create_run_gate(
    pool: &SqlitePool,
    input: &NewRunGateInput<'_>,
) -> AppResult<CapabilityRunGateRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let (gate, inserted) = insert_run_gate_tx(&mut tx, input).await?;
    if inserted {
        bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
    }
    Ok(gate)
}

/// Atomically records the final attempt, creates a pending proposal gate, and moves the run to
/// `AwaitingGate` inside ONE `BEGIN IMMEDIATE` transaction with ONE `StateDomain::Orchestration` bump.
pub(crate) async fn finalize_proposal_gate(
    pool: &SqlitePool,
    attempt_input: &NewRunAttemptInput<'_>,
    gate_input: &NewRunGateInput<'_>,
    run_summary_json: &serde_json::Value,
) -> AppResult<CapabilityRunGateRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let _ = insert_run_attempt_tx(&mut tx, attempt_input).await?;
    let (gate, _inserted) = insert_run_gate_tx(&mut tx, gate_input).await?;
    let mut summary = run_summary_json.clone();
    if let Some(obj) = summary.as_object_mut() {
        obj.insert("gateId".to_string(), serde_json::json!(gate.id));
    }
    let _ = update_run_status_tx(
        &mut tx,
        gate_input.run_id,
        RunStatus::AwaitingGate,
        Some(&summary),
        None,
        None,
    )
    .await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(gate)
}

pub async fn cancel_run(pool: &SqlitePool, run_id: &str) -> AppResult<CapabilityRunRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let row = sqlx::query("SELECT * FROM capability_runs WHERE id = ?1")
        .bind(run_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("capability run not found: {run_id}")))?;
    let current = decode_run_row(&row)?;
    if current.status == RunStatus::Cancelled {
        return Ok(current);
    }
    let updated =
        update_run_status_tx(&mut tx, run_id, RunStatus::Cancelled, None, None, None).await?;
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "UPDATE capability_run_tasks SET status = 'cancelled', updated_at = ?1 WHERE run_id = ?2 AND status IN ('pending', 'running')",
    )
    .bind(&now)
    .bind(run_id)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    sqlx::query(
        "UPDATE capability_run_gates SET status = 'expired', decided_at = ?1 WHERE run_id = ?2 AND status = 'pending'",
    )
    .bind(&now)
    .bind(run_id)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(updated)
}

pub async fn decide_gate(
    pool: &SqlitePool,
    params: &GateDecideParams,
) -> AppResult<GateDecisionOutcome> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let outcome = update_gate_decision_tx(&mut tx, params).await?;
    if !outcome.idempotent_replay {
        if outcome.gate.gate_kind == crate::capabilities::TOPIC_GROUPING_GATE_KIND {
            let next_run_status = match params.decision {
                crate::runs::types::GateDecision::Approve => RunStatus::Succeeded,
                crate::runs::types::GateDecision::Reject => RunStatus::Cancelled,
            };
            let _ = update_run_status_tx(
                &mut tx,
                &outcome.gate.run_id,
                next_run_status,
                None,
                None,
                None,
            )
            .await?;
        }
        bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
            .await
            .map_err(db_err)?;
        tx.commit().await.map_err(db_err)?;
    }
    Ok(outcome)
}

pub async fn list_runs(
    pool: &SqlitePool,
    params: &RunListParams,
) -> AppResult<Vec<CapabilityRunRecord>> {
    let limit = i64::from(params.limit.unwrap_or(50).clamp(1, 500));
    let offset = i64::from(params.offset.unwrap_or(0));
    let status_filter = params.status.map(RunStatus::as_str);
    let rows = sqlx::query(
        "SELECT * FROM capability_runs \
         WHERE (?1 IS NULL OR capability_id = ?1) \
           AND (?2 IS NULL OR status = ?2) \
         ORDER BY created_at DESC \
         LIMIT ?3 OFFSET ?4",
    )
    .bind(params.capability_id.as_deref())
    .bind(status_filter)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(decode_run_row).collect()
}

pub async fn get_run_detail(pool: &SqlitePool, run_id: &str) -> AppResult<CapabilityRunDetail> {
    let run_row = sqlx::query("SELECT * FROM capability_runs WHERE id = ?1")
        .bind(run_id)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?
        .ok_or_else(|| AppError::NotFound(format!("capability run not found: {run_id}")))?;
    let run = decode_run_row(&run_row)?;
    let task_rows =
        sqlx::query("SELECT * FROM capability_run_tasks WHERE run_id = ?1 ORDER BY ordinal ASC")
            .bind(run_id)
            .fetch_all(pool)
            .await
            .map_err(db_err)?;
    let attempt_rows = sqlx::query(
        "SELECT * FROM capability_run_attempts WHERE run_id = ?1 ORDER BY attempt_no ASC, created_at ASC",
    )
    .bind(run_id)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    let gate_rows =
        sqlx::query("SELECT * FROM capability_run_gates WHERE run_id = ?1 ORDER BY created_at ASC")
            .bind(run_id)
            .fetch_all(pool)
            .await
            .map_err(db_err)?;

    Ok(CapabilityRunDetail {
        run,
        tasks: task_rows
            .iter()
            .map(decode_task_row)
            .collect::<AppResult<_>>()?,
        attempts: attempt_rows
            .iter()
            .map(decode_attempt_row)
            .collect::<AppResult<_>>()?,
        gates: gate_rows
            .iter()
            .map(decode_gate_row)
            .collect::<AppResult<_>>()?,
    })
}

pub async fn list_gates(
    pool: &SqlitePool,
    params: &GateListParams,
) -> AppResult<Vec<CapabilityRunGateRecord>> {
    let limit = i64::from(params.limit.unwrap_or(50).clamp(1, 500));
    let status_filter = params.status.map(GateStatus::as_str);
    let rows = sqlx::query(
        "SELECT * FROM capability_run_gates \
         WHERE (?1 IS NULL OR run_id = ?1) \
           AND (?2 IS NULL OR status = ?2) \
         ORDER BY created_at DESC \
         LIMIT ?3",
    )
    .bind(params.run_id.as_deref())
    .bind(status_filter)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(decode_gate_row).collect()
}
