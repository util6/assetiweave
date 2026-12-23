use crate::contracts::StateDomain;
use crate::db::StoreError;
use crate::db::StoreResult;
use chrono::Utc;
use sqlx::SqlitePool;

/// `INSERT ... ON CONFLICT ... revision = revision + 1`.
///
/// Fixed-size by construction: the `domain` primary key collapses
/// every operation onto one row.
const UPSERT_STATE_REVISION: &str = r#"
INSERT INTO state_revisions (domain, revision, updated_at)
VALUES (?1, 1, ?2)
ON CONFLICT(domain) DO UPDATE SET
    revision = revision + 1,
    updated_at = excluded.updated_at
RETURNING revision
"#;

const SELECT_STATE_REVISIONS: &str = r#"
SELECT domain, revision
FROM state_revisions
"#;

/// Advance one domain's revision inside the caller's active transaction.
///
/// Requiring `&mut sqlx::Transaction<'_, sqlx::Sqlite>` at the type level
/// ensures bare `*_tx(conn: &mut SqliteConnection)` primitives and
/// non-transactional callers cannot bump a revision directly: a rolled back
/// business write therefore leaves the revision untouched.
/// Returns the new revision value.
///
/// Exactly one call per logical write — never once per written row.
pub async fn bump_state_revision_sqlx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    domain: StateDomain,
) -> StoreResult<i64> {
    let updated_at = Utc::now().to_rfc3339();
    let revision = sqlx::query_scalar::<_, i64>(UPSERT_STATE_REVISION)
        .bind(domain.as_str())
        .bind(updated_at)
        .fetch_one(&mut **tx)
        .await?;
    Ok(revision)
}

/// Read every domain revision with a single range read.
///
/// Missing domains are filled in as `0`; never an error. Persisted identifiers
/// that this build does not know are ignored (they belong to a newer schema).
pub async fn load_state_revisions_sqlx(
    pool: &SqlitePool,
) -> StoreResult<crate::contracts::StateRevisions> {
    let rows = sqlx::query_as::<_, (String, i64)>(SELECT_STATE_REVISIONS)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut revisions = crate::contracts::StateRevisions::new();
    for (domain, revision) in rows {
        if let Some(domain) = StateDomain::parse(&domain) {
            revisions.set(domain, revision);
        }
    }
    Ok(revisions)
}

#[cfg(test)]
#[path = "state_revisions_tests.rs"]
mod tests;
