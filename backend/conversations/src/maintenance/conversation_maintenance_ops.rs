use std::collections::HashSet;

use asset_core::contracts::{AppError, AppResult};
use serde_json::Value;
use sqlx::SqlitePool;
use tokio_util::sync::CancellationToken;

#[allow(unused_imports)]
pub use crate::maintenance::maintenance_repo::{
    audit_issue_source_scope, conversation_audit_fingerprint, AuditIssue, AUDIT_SCHEMA_VERSION,
    AUDIT_STAGE_COUNT,
};

pub async fn audit_conversation_data_sqlx<F>(
    pool: &SqlitePool,
    record_kind: Option<&str>,
    source_id: Option<&str>,
    include_resolved: bool,
    cancellation: Option<&CancellationToken>,
    on_progress: &mut F,
) -> AppResult<Value>
where
    F: FnMut(usize, usize, Option<String>),
{
    crate::maintenance::maintenance_repo::audit_conversation_data_sqlx(
        pool,
        record_kind,
        source_id,
        include_resolved,
        cancellation,
        on_progress,
    )
    .await
    .map_err(AppError::from)
}

pub fn ensure_maintenance_not_cancelled(cancellation: Option<&CancellationToken>) -> AppResult<()> {
    crate::maintenance::maintenance_repo::ensure_maintenance_not_cancelled(cancellation)
        .map_err(AppError::from)
}

pub async fn resolve_safe_conversation_audit_issues_sqlx(
    pool: &SqlitePool,
    record_kind: Option<&str>,
    source_id: Option<&str>,
    active_fingerprints: &HashSet<String>,
    cancellation: Option<&CancellationToken>,
) -> AppResult<u64> {
    crate::maintenance::maintenance_repo::resolve_safe_conversation_audit_issues_sqlx(
        pool,
        record_kind,
        source_id,
        active_fingerprints,
        cancellation,
    )
    .await
    .map_err(AppError::from)
}

pub async fn apply_safe_conversation_repairs_sqlx(
    pool: &SqlitePool,
    record_kind: Option<&str>,
    source_id: Option<&str>,
    cancellation: Option<&CancellationToken>,
) -> AppResult<Value> {
    crate::maintenance::maintenance_repo::apply_safe_conversation_repairs_sqlx(
        pool,
        record_kind,
        source_id,
        cancellation,
    )
    .await
    .map_err(AppError::from)
}

pub fn validate_conversation_maintenance_scope(
    record_kind: Option<&str>,
    source_id: Option<&str>,
) -> AppResult<()> {
    if let Some(record_kind) = record_kind {
        if !matches!(record_kind, "session" | "web") {
            return Err(AppError::Validation(format!(
                "unsupported conversation record kind: {record_kind}"
            )));
        }
    }
    if source_id.is_some_and(|value| value.trim().is_empty()) {
        return Err(AppError::Validation(
            "conversation maintenance source_id must not be empty".to_string(),
        ));
    }
    Ok(())
}
