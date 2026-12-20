use std::collections::HashSet;

use chrono::Utc;
use serde_json::{json, Value};
use sqlx::{AssertSqlSafe, SqlitePool};

use crate::backend::application::prelude::*;

pub const AUDIT_SCHEMA_VERSION: u32 = 1;
pub const AUDIT_STAGE_COUNT: usize = 10;

#[derive(Debug, Clone)]
pub struct AuditIssue {
    pub category: &'static str,
    pub severity: &'static str,
    pub auto_repairable: bool,
    pub affected_count: i64,
    pub details: Value,
}

pub async fn audit_conversation_data_sqlx<F>(
    pool: &SqlitePool,
    record_kind: Option<&str>,
    source_id: Option<&str>,
    include_resolved: bool,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut F,
) -> AppResult<Value>
where
    F: FnMut(usize, usize, Option<String>),
{
    let families = match record_kind {
        Some("session") => vec![("session", "conversation")],
        Some("web") => vec![("web", "web_record")],
        _ => vec![("session", "conversation"), ("web", "web_record")],
    };
    let family_check_count = families.len() * 3;
    let mut issues = Vec::new();
    let mut progress_index = 0;
    for (family_kind, table_prefix) in families {
        ensure_maintenance_not_cancelled(cancellation)?;
        let sessions = format!("{table_prefix}_sessions");
        let turns = format!("{table_prefix}_turns");
        let qa = format!("{table_prefix}_turn_qa");
        let docs = format!("{table_prefix}_turn_docs");
        let part_index = format!("{table_prefix}_part_index");
        let checks = [
            (
                "orphan_turns",
                format!(
                    "SELECT COUNT(*) FROM {turns} t LEFT JOIN {sessions} s ON s.session_id = t.session_id WHERE s.session_id IS NULL AND ?1 IS NULL"
                ),
                "error",
                true,
                "Turn references a missing Session",
            ),
            (
                "orphan_parts",
                format!(
                    "SELECT (SELECT COUNT(*) FROM {qa} q LEFT JOIN {turns} t ON t.session_id = q.session_id AND t.turn_index = q.turn_index WHERE t.session_id IS NULL AND ?1 IS NULL) \
                          + (SELECT COUNT(*) FROM {docs} d LEFT JOIN {turns} t ON t.session_id = d.session_id AND t.turn_index = d.turn_index WHERE t.session_id IS NULL AND ?1 IS NULL) \
                          + (SELECT COUNT(*) FROM {part_index} pi LEFT JOIN {turns} t ON t.session_id = pi.session_id AND t.turn_index = pi.turn_index WHERE t.session_id IS NULL AND ?1 IS NULL)"
                ),
                "error",
                true,
                "QA/Doc/PartIndex row references a missing Turn",
            ),
            (
                "legacy_split_shell_parts",
                "SELECT 0 WHERE 1 = 1 OR ?1 IS NULL".to_string(),
                "warning",
                false,
                "one historical execution identifier is stored by multiple Parts",
            ),
        ];
        for (category, query, severity, auto_repairable, detail) in checks {
            ensure_maintenance_not_cancelled(cancellation)?;
            on_progress(
                progress_index,
                family_check_count + 2,
                Some(format!("{family_kind}.{category}")),
            );
            progress_index += 1;
            let count = sqlx::query_scalar::<_, i64>(AssertSqlSafe(query))
                .bind(source_id)
                .fetch_one(pool)
                .await
                .map_err(AppError::external)?;
            if count == 0 {
                continue;
            }
            let issue = AuditIssue {
                category,
                severity,
                auto_repairable,
                affected_count: count,
                details: json!({ "message": detail, "record_kind": family_kind }),
            };
            persist_audit_issue_sqlx(pool, &issue, family_kind, source_id).await?;
            issues.push(issue);
        }
    }

    on_progress(
        family_check_count,
        family_check_count + 2,
        Some("question_snapshot_dependencies".to_string()),
    );
    ensure_maintenance_not_cancelled(cancellation)?;
    let snapshot_count = if record_kind.is_none() && source_id.is_none() {
        let snapshot_query = if include_resolved {
            "SELECT COALESCE(SUM(affected_count), 0) FROM conversation_data_audit_issues WHERE category = 'question_snapshot_dependencies'"
        } else {
            "SELECT COALESCE(SUM(affected_count), 0) FROM conversation_data_audit_issues WHERE category = 'question_snapshot_dependencies' AND status = 'open'"
        };
        sqlx::query_scalar::<_, i64>(snapshot_query)
            .fetch_one(pool)
            .await
            .map_err(AppError::external)?
    } else {
        0
    };
    if snapshot_count > 0 {
        let issue = AuditIssue {
            category: "question_snapshot_dependencies",
            severity: "warning",
            auto_repairable: false,
            affected_count: snapshot_count,
            details: json!({ "message": "Question snapshot history requires review after the contract migration" }),
        };
        issues.push(issue);
    }

    on_progress(
        family_check_count + 1,
        family_check_count + 2,
        Some("search_index_mismatch".to_string()),
    );
    ensure_maintenance_not_cancelled(cancellation)?;
    let search_count = sqlx::query_scalar::<_, i64>(
        "SELECT CASE WHEN EXISTS (SELECT 1 FROM conversation_search_index_state s WHERE s.id = 1 AND s.health = 'ready' AND s.indexed_revision IS NOT NULL AND s.indexed_revision = s.source_revision) THEN 0 ELSE 1 END",
    )
    .fetch_one(pool)
    .await
    .map_err(AppError::external)?;
    if search_count > 0 {
        let issue = AuditIssue {
            category: "search_index_mismatch",
            severity: "warning",
            auto_repairable: true,
            affected_count: search_count,
            details: json!({ "message": "search index is missing, stale, or incompatible with source revision" }),
        };
        persist_audit_issue_sqlx(pool, &issue, "all", None).await?;
        issues.push(issue);
    }
    on_progress(
        family_check_count + 2,
        family_check_count + 2,
        Some("completed".to_string()),
    );

    let issue_count = issues.len();
    let affected_count = issues.iter().map(|issue| issue.affected_count).sum::<i64>();
    Ok(json!({
        "schema_version": AUDIT_SCHEMA_VERSION,
        "record_kind": record_kind,
        "source_id": source_id,
        "include_resolved": include_resolved,
        "issue_count": issue_count,
        "affected_count": affected_count,
        "issues": issues.iter().map(|issue| json!({
            "category": issue.category,
            "severity": issue.severity,
            "auto_repairable": issue.auto_repairable,
            "affected_count": issue.affected_count,
            "details": issue.details,
        })).collect::<Vec<_>>(),
    }))
}

pub fn ensure_maintenance_not_cancelled(
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<()> {
    if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(AppError::Cancelled(
            "conversation data maintenance cancelled".to_string(),
        ));
    }
    Ok(())
}

async fn persist_audit_issue_sqlx(
    pool: &SqlitePool,
    issue: &AuditIssue,
    record_kind: &str,
    source_id: Option<&str>,
) -> AppResult<()> {
    let now = Utc::now().to_rfc3339();
    let fingerprint = conversation_audit_fingerprint(record_kind, issue.category, source_id);
    sqlx::query(
        r#"
        INSERT INTO conversation_data_audit_issues (
            id, category, fingerprint, severity, auto_repairable, status,
            affected_count, sample_ids_json, details_json, first_seen_at, last_seen_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, 'open', ?6, '[]', ?7, ?8, ?8)
        ON CONFLICT DO UPDATE SET
            status = 'open',
            category = excluded.category,
            severity = excluded.severity,
            auto_repairable = excluded.auto_repairable,
            affected_count = excluded.affected_count,
            details_json = excluded.details_json,
            last_seen_at = excluded.last_seen_at,
            resolved_at = NULL
        "#,
    )
    .bind(&fingerprint)
    .bind(issue.category)
    .bind(&fingerprint)
    .bind(issue.severity)
    .bind(issue.auto_repairable)
    .bind(issue.affected_count)
    .bind(issue.details.to_string())
    .bind(now)
    .execute(pool)
    .await
    .map_err(AppError::external)?;
    Ok(())
}

pub async fn resolve_safe_conversation_audit_issues_sqlx(
    pool: &SqlitePool,
    record_kind: Option<&str>,
    source_id: Option<&str>,
    active_fingerprints: &HashSet<String>,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<u64> {
    const SAFE_CATEGORIES: [&str; 5] = [
        "orphan_parts",
        "orphan_memberships",
        "orphan_questions",
        "orphan_turns",
        "search_index_mismatch",
    ];
    let prefixes = match record_kind {
        Some("session") => vec!["session", "all"],
        Some("web") => vec!["web", "all"],
        _ => vec!["session", "web", "all"],
    };
    let now = Utc::now().to_rfc3339();
    let mut resolved = 0;
    for category in SAFE_CATEGORIES {
        for prefix in &prefixes {
            ensure_maintenance_not_cancelled(cancellation)?;
            let fingerprint = conversation_audit_fingerprint(
                prefix,
                category,
                audit_issue_source_scope(category, source_id),
            );
            if active_fingerprints.contains(&fingerprint) {
                continue;
            }
            resolved += sqlx::query(
                r#"
                UPDATE conversation_data_audit_issues
                SET status = 'resolved', resolved_at = ?2, last_seen_at = ?2
                WHERE fingerprint = ?1 AND status = 'open'
                "#,
            )
            .bind(fingerprint)
            .bind(&now)
            .execute(pool)
            .await
            .map_err(AppError::external)?
            .rows_affected();
        }
    }
    ensure_maintenance_not_cancelled(cancellation)?;
    Ok(resolved)
}

pub fn conversation_audit_fingerprint(
    record_kind: &str,
    category: &str,
    source_id: Option<&str>,
) -> String {
    source_id.map_or_else(
        || format!("{record_kind}:{category}"),
        |source_id| format!("{record_kind}:{category}:source:{source_id}"),
    )
}

pub fn audit_issue_source_scope<'a>(category: &str, source_id: Option<&'a str>) -> Option<&'a str> {
    if category == "search_index_mismatch" {
        None
    } else {
        source_id
    }
}

pub async fn apply_safe_conversation_repairs_sqlx(
    pool: &SqlitePool,
    record_kind: Option<&str>,
    source_id: Option<&str>,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> AppResult<Value> {
    let families = match record_kind {
        Some("session") => vec![("conversation", "conversation")],
        Some("web") => vec![("web_record", "web_record")],
        _ => vec![
            ("conversation", "conversation"),
            ("web_record", "web_record"),
        ],
    };
    let mut deleted_parts = 0u64;
    let deleted_memberships = 0u64;
    let deleted_questions = 0u64;
    let mut deleted_turns = 0u64;
    ensure_maintenance_not_cancelled(cancellation)?;
    let mut tx = crate::backend::store::begin_immediate(pool)
        .await
        .map_err(AppError::from)?;
    for (prefix, _) in families {
        ensure_maintenance_not_cancelled(cancellation)?;
        let sessions = format!("{prefix}_sessions");
        let turns = format!("{prefix}_turns");
        let qa = format!("{prefix}_turn_qa");
        let docs = format!("{prefix}_turn_docs");
        let part_index = format!("{prefix}_part_index");
        ensure_maintenance_not_cancelled(cancellation)?;
        deleted_parts += sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {qa} WHERE NOT EXISTS (SELECT 1 FROM {turns} t WHERE t.session_id = {qa}.session_id AND t.turn_index = {qa}.turn_index) AND ?1 IS NULL"
        )))
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::external)?
        .rows_affected();
        deleted_parts += sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {docs} WHERE NOT EXISTS (SELECT 1 FROM {turns} t WHERE t.session_id = {docs}.session_id AND t.turn_index = {docs}.turn_index) AND ?1 IS NULL"
        )))
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::external)?
        .rows_affected();
        deleted_parts += sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {part_index} WHERE NOT EXISTS (SELECT 1 FROM {turns} t WHERE t.session_id = {part_index}.session_id AND t.turn_index = {part_index}.turn_index) AND ?1 IS NULL"
        )))
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::external)?
        .rows_affected();
        ensure_maintenance_not_cancelled(cancellation)?;
        deleted_turns += sqlx::query(AssertSqlSafe(format!(
            "DELETE FROM {turns} WHERE NOT EXISTS (SELECT 1 FROM {sessions} s WHERE s.session_id = {turns}.session_id) AND ?1 IS NULL"
        )))
        .bind(source_id)
        .execute(&mut *tx)
        .await
        .map_err(AppError::external)?
        .rows_affected();
    }
    ensure_maintenance_not_cancelled(cancellation)?;
    crate::backend::store::bump_conversation_search_source_revision_sqlx_tx(&mut tx).await?;
    ensure_maintenance_not_cancelled(cancellation)?;
    tx.commit().await.map_err(AppError::external)?;
    Ok(json!({
        "deleted_parts": deleted_parts,
        "deleted_memberships": deleted_memberships,
        "deleted_questions": deleted_questions,
        "deleted_turns": deleted_turns,
        "scope": { "record_kind": record_kind, "source_id": source_id },
        "non_destructive_categories": [
            "duplicate_memberships",
            "cross_session_memberships",
            "legacy_split_shell_parts",
            "question_snapshot_dependencies"
        ],
    }))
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
