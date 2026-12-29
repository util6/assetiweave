//! Durable `capability_automations` store and deterministic zero-AI `precheck` (ADR-0031 T11).
//!
//! Invariant: when `precheck` finds no new data (and `force == false`), `trigger_automation`
//! records `last_checked_at`, bumps `StateDomain::Orchestration`, and returns immediately with
//! ZERO LLM calls and ZERO `capability_runs` rows created.

use asset_core::contracts::{AppError, AppResult, StateDomain};
use asset_core::db::{begin_immediate, bump_state_revision_sqlx};
use chrono::Utc;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sqlx::{sqlite::SqliteRow, Row, SqliteConnection, SqlitePool};
use uuid::Uuid;

use crate::capabilities::{
    MemoryCognitionCapability, MemoryCognitionInput, TopicGroupingCapability, TopicGroupingInput,
    CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID, MEMORY_COGNITION_CAPABILITY_ID,
};
use crate::engine::CapabilityExecContext;
use crate::runs::types::RunTriggerKind;

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityAutomationRecord {
    pub id: String,
    pub capability_id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule_expr: Option<String>,
    pub precheck_kind: String,
    pub config_json: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_triggered_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAutomationParams {
    #[serde(alias = "capability_id")]
    pub capability_id: String,
    pub name: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, alias = "schedule_expr")]
    pub schedule_expr: Option<String>,
    #[serde(alias = "precheck_kind")]
    pub precheck_kind: String,
    #[serde(default = "default_json_object", alias = "config_json")]
    pub config_json: serde_json::Value,
}

fn default_json_object() -> serde_json::Value {
    serde_json::json!({})
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationListParams {
    #[serde(default, alias = "capability_id")]
    pub capability_id: Option<String>,
    #[serde(default, alias = "enabled_only")]
    pub enabled_only: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationToggleParams {
    #[serde(alias = "automation_id")]
    pub automation_id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationTriggerParams {
    #[serde(alias = "automation_id")]
    pub automation_id: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationTriggerOutcome {
    pub automation: CapabilityAutomationRecord,
    pub triggered: bool,
    pub precheck_passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

fn db_err(error: impl std::fmt::Display) -> AppError {
    AppError::External(error.to_string())
}

fn decode_automation_row(row: &SqliteRow) -> AppResult<CapabilityAutomationRecord> {
    let config_raw: String = row.try_get("config_json").map_err(db_err)?;
    let config_json = serde_json::from_str(&config_raw).unwrap_or_else(|_| serde_json::json!({}));
    let enabled_int: i64 = row.try_get("enabled").map_err(db_err)?;
    Ok(CapabilityAutomationRecord {
        id: row.try_get("id").map_err(db_err)?,
        capability_id: row.try_get("capability_id").map_err(db_err)?,
        name: row.try_get("name").map_err(db_err)?,
        enabled: enabled_int != 0,
        schedule_expr: row.try_get("schedule_expr").map_err(db_err)?,
        precheck_kind: row.try_get("precheck_kind").map_err(db_err)?,
        config_json,
        last_run_id: row.try_get("last_run_id").map_err(db_err)?,
        last_checked_at: row.try_get("last_checked_at").map_err(db_err)?,
        last_triggered_at: row.try_get("last_triggered_at").map_err(db_err)?,
        created_at: row.try_get("created_at").map_err(db_err)?,
        updated_at: row.try_get("updated_at").map_err(db_err)?,
    })
}

/// Pure transactional insert (NEVER bumps `state_revisions`).
pub async fn insert_automation_tx(
    conn: &mut SqliteConnection,
    params: &CreateAutomationParams,
) -> AppResult<CapabilityAutomationRecord> {
    let id = format!("auto-{}", Uuid::new_v4().simple());
    let now = Utc::now().to_rfc3339();
    let config_text = serde_json::to_string(&params.config_json).map_err(db_err)?;
    sqlx::query(
        "INSERT INTO capability_automations \
         (id, capability_id, name, enabled, schedule_expr, precheck_kind, config_json, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(&id)
    .bind(params.capability_id.trim())
    .bind(params.name.trim())
    .bind(i64::from(params.enabled))
    .bind(params.schedule_expr.as_deref())
    .bind(params.precheck_kind.trim())
    .bind(&config_text)
    .bind(&now)
    .bind(&now)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    let row = sqlx::query("SELECT * FROM capability_automations WHERE id = ?1")
        .bind(&id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    decode_automation_row(&row)
}

/// Pure transactional toggle (NEVER bumps `state_revisions`).
pub async fn set_automation_enabled_tx(
    conn: &mut SqliteConnection,
    automation_id: &str,
    enabled: bool,
) -> AppResult<CapabilityAutomationRecord> {
    let now = Utc::now().to_rfc3339();
    let result = sqlx::query(
        "UPDATE capability_automations SET enabled = ?1, updated_at = ?2 WHERE id = ?3",
    )
    .bind(i64::from(enabled))
    .bind(&now)
    .bind(automation_id)
    .execute(&mut *conn)
    .await
    .map_err(db_err)?;
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "capability automation not found: {automation_id}"
        )));
    }
    let row = sqlx::query("SELECT * FROM capability_automations WHERE id = ?1")
        .bind(automation_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    decode_automation_row(&row)
}

/// Pure transactional check/trigger stamp (NEVER bumps `state_revisions`).
pub async fn record_automation_check_tx(
    conn: &mut SqliteConnection,
    automation_id: &str,
    triggered_run_id: Option<&str>,
) -> AppResult<CapabilityAutomationRecord> {
    let now = Utc::now().to_rfc3339();
    let result = if let Some(run_id) = triggered_run_id {
        sqlx::query(
            "UPDATE capability_automations \
             SET last_checked_at = ?1, last_triggered_at = ?1, last_run_id = ?2, updated_at = ?1 \
             WHERE id = ?3",
        )
        .bind(&now)
        .bind(run_id)
        .bind(automation_id)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?
    } else {
        sqlx::query(
            "UPDATE capability_automations \
             SET last_checked_at = ?1, updated_at = ?1 \
             WHERE id = ?2",
        )
        .bind(&now)
        .bind(automation_id)
        .execute(&mut *conn)
        .await
        .map_err(db_err)?
    };
    if result.rows_affected() == 0 {
        return Err(AppError::NotFound(format!(
            "capability automation not found: {automation_id}"
        )));
    }
    let row = sqlx::query("SELECT * FROM capability_automations WHERE id = ?1")
        .bind(automation_id)
        .fetch_one(&mut *conn)
        .await
        .map_err(db_err)?;
    decode_automation_row(&row)
}

pub async fn create_automation(
    pool: &SqlitePool,
    params: &CreateAutomationParams,
) -> AppResult<CapabilityAutomationRecord> {
    if params.name.trim().is_empty() || params.capability_id.trim().is_empty() {
        return Err(AppError::Validation(
            "automation capability_id and name must not be empty".to_string(),
        ));
    }
    validate_precheck_kind(&params.precheck_kind)?;
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let record = insert_automation_tx(&mut tx, params).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(record)
}

pub async fn list_automations(
    pool: &SqlitePool,
    params: &AutomationListParams,
) -> AppResult<Vec<CapabilityAutomationRecord>> {
    let rows = sqlx::query(
        "SELECT * FROM capability_automations \
         WHERE (?1 IS NULL OR capability_id = ?1) \
           AND (?2 = 0 OR enabled = 1) \
         ORDER BY created_at DESC",
    )
    .bind(params.capability_id.as_deref())
    .bind(i64::from(params.enabled_only))
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.iter().map(decode_automation_row).collect()
}

pub async fn get_automation(
    pool: &SqlitePool,
    automation_id: &str,
) -> AppResult<CapabilityAutomationRecord> {
    let row = sqlx::query("SELECT * FROM capability_automations WHERE id = ?1")
        .bind(automation_id)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?
        .ok_or_else(|| {
            AppError::NotFound(format!("capability automation not found: {automation_id}"))
        })?;
    decode_automation_row(&row)
}

pub async fn set_automation_enabled(
    pool: &SqlitePool,
    automation_id: &str,
    enabled: bool,
) -> AppResult<CapabilityAutomationRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let record = set_automation_enabled_tx(&mut tx, automation_id, enabled).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(record)
}

pub async fn record_automation_check(
    pool: &SqlitePool,
    automation_id: &str,
    triggered_run_id: Option<&str>,
) -> AppResult<CapabilityAutomationRecord> {
    let mut tx = begin_immediate(pool).await.map_err(db_err)?;
    let record = record_automation_check_tx(&mut tx, automation_id, triggered_run_id).await?;
    bump_state_revision_sqlx(&mut tx, StateDomain::Orchestration)
        .await
        .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(record)
}

fn validate_precheck_kind(raw: &str) -> AppResult<()> {
    match raw.trim() {
        "memory_unprocessed_sessions" | "topic_grouping_skill_invocations" | "always" => Ok(()),
        other => Err(AppError::Validation(format!(
            "unknown automation precheck_kind '{other}'"
        ))),
    }
}

/// Zero-AI deterministic precheck evaluated before allocating any run or invoking any model.
pub async fn evaluate_automation_precheck(
    ctx: &CapabilityExecContext,
    record: &CapabilityAutomationRecord,
) -> AppResult<bool> {
    match record.precheck_kind.trim() {
        "memory_unprocessed_sessions" => {
            let project_slug = record
                .config_json
                .get("projectSlug")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(memory::project_path_to_slug);
            if let Some(target_slug) = project_slug {
                let unprocessed = ctx
                    .memory()
                    .list_unprocessed_conversation_sessions(memory::UnprocessedSessionScanParams {
                        list: conversations::ConversationSessionListParams {
                            adapter_id: None,
                            source_id: None,
                            query: None,
                            limit: None,
                            offset: None,
                            project_path: None,
                            since: None,
                            until: None,
                            window: None,
                            range: None,
                            parent_session_id: None,
                            order_asc: true,
                            model_tag_ids: None,
                            skill_ids: None,
                        },
                        limit: 200,
                        offset: 0,
                    })
                    .await?;
                Ok(unprocessed.iter().any(|item| {
                    memory::project_path_to_slug(item.session.project_path.as_deref().unwrap_or(""))
                        == target_slug
                }))
            } else {
                ctx.memory().has_pending_memory_work(Utc::now()).await
            }
        }
        "topic_grouping_skill_invocations" => {
            let overview = ctx
                .conversations()
                .list_conversation_skill_invocation_overview(Default::default())
                .await?;
            if overview.total_invoked_skills == 0 {
                return Ok(false);
            }
            if let Some(since) = record
                .last_triggered_at
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let newer = ctx
                    .conversations()
                    .list_conversation_sessions(conversations::ConversationSessionListParams {
                        adapter_id: None,
                        source_id: None,
                        query: None,
                        limit: Some(1),
                        offset: None,
                        project_path: None,
                        since: Some(since.to_string()),
                        until: None,
                        window: None,
                        range: None,
                        parent_session_id: None,
                        order_asc: false,
                        model_tag_ids: None,
                        skill_ids: None,
                    })
                    .await?;
                Ok(!newer.is_empty())
            } else {
                Ok(true)
            }
        }
        "always" => Ok(true),
        other => Err(AppError::Validation(format!(
            "unknown automation precheck_kind '{other}'"
        ))),
    }
}

/// Evaluates `enabled` + `precheck` and triggers the bound capability only when eligible (or `force=true`).
pub async fn trigger_automation(
    ctx: &CapabilityExecContext,
    params: &AutomationTriggerParams,
) -> AppResult<AutomationTriggerOutcome> {
    let pool = ctx.kernel().pool();
    let record = get_automation(pool, &params.automation_id).await?;
    if !record.enabled && !params.force {
        return Ok(AutomationTriggerOutcome {
            automation: record,
            triggered: false,
            precheck_passed: false,
            skipped_reason: Some("automation_disabled".to_string()),
            run_id: None,
        });
    }
    let precheck_passed = if params.force {
        true
    } else {
        evaluate_automation_precheck(ctx, &record).await?
    };

    if !precheck_passed {
        let updated = record_automation_check(pool, &record.id, None).await?;
        return Ok(AutomationTriggerOutcome {
            automation: updated,
            triggered: false,
            precheck_passed: false,
            skipped_reason: Some("precheck_no_new_data".to_string()),
            run_id: None,
        });
    }

    let run_id = match record.capability_id.as_str() {
        MEMORY_COGNITION_CAPABILITY_ID => {
            let output = MemoryCognitionCapability::new()
                .run(
                    ctx,
                    MemoryCognitionInput {
                        project_slug: record
                            .config_json
                            .get("projectSlug")
                            .and_then(serde_json::Value::as_str)
                            .map(ToString::to_string),
                        max_sessions_per_batch: record
                            .config_json
                            .get("maxSessionsPerBatch")
                            .and_then(serde_json::Value::as_u64)
                            .map(|n| n as usize),
                        dry_run: false,
                        trigger_kind: Some(RunTriggerKind::Automation),
                        ..Default::default()
                    },
                )
                .await?;
            output.run_id
        }
        CONVERSATION_TOPIC_GROUPING_CAPABILITY_ID => {
            let output = TopicGroupingCapability::new()
                .run(
                    ctx,
                    TopicGroupingInput {
                        limit: record
                            .config_json
                            .get("limit")
                            .and_then(serde_json::Value::as_u64)
                            .map(|n| n as usize),
                        trigger_kind: Some(RunTriggerKind::Automation),
                    },
                )
                .await?;
            Some(output.run_id)
        }
        other => {
            return Err(AppError::Validation(format!(
                "automation capability '{other}' does not support automated triggers"
            )));
        }
    };

    let updated = record_automation_check(pool, &record.id, run_id.as_deref()).await?;
    Ok(AutomationTriggerOutcome {
        automation: updated,
        triggered: true,
        precheck_passed: true,
        skipped_reason: None,
        run_id,
    })
}

#[cfg(test)]
#[path = "automation_tests.rs"]
mod tests;
