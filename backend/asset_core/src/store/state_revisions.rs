use crate::backend::domain::StateDomain;
use crate::backend::store::{StoreError, StoreResult};
use chrono::Utc;
use sqlx::{SqliteConnection, SqlitePool};

/// `INSERT ... ON CONFLICT ... revision = revision + 1`.
///
/// Fixed-size by construction: the `(tenant_id, domain)` primary key collapses
/// every operation onto one row.
const UPSERT_STATE_REVISION: &str = r#"
INSERT INTO state_revisions (tenant_id, domain, revision, updated_at)
VALUES (?1, ?2, 1, ?3)
ON CONFLICT(tenant_id, domain) DO UPDATE SET
    revision = revision + 1,
    updated_at = excluded.updated_at
RETURNING revision
"#;

const SELECT_STATE_REVISIONS: &str = r#"
SELECT domain, revision
FROM state_revisions
WHERE tenant_id = ?1
"#;

/// Advance one domain's revision inside the caller's transaction.
///
/// The caller must already hold the transaction that carries the business
/// write: a rolled back business write therefore leaves the revision untouched.
/// Returns the new revision value.
///
/// Exactly one call per logical write — never once per written row.
pub async fn bump_state_revision_sqlx(
    connection: &mut SqliteConnection,
    tenant_id: &str,
    domain: StateDomain,
) -> StoreResult<i64> {
    let updated_at = Utc::now().to_rfc3339();
    let revision = sqlx::query_scalar::<_, i64>(UPSERT_STATE_REVISION)
        .bind(tenant_id)
        .bind(domain.as_str())
        .bind(updated_at)
        .fetch_one(&mut *connection)
        .await?;
    Ok(revision)
}

/// Advance one domain's revision for every tenant inside the caller's transaction.
///
/// Global tables (`plugin_enablements`, shared package tables, `tenants`) can
/// affect whichever tenant a resident window is currently viewing, so bumping
/// every tenant row guarantees the active window observes the change.
pub async fn bump_state_revision_all_tenants_sqlx(
    connection: &mut SqliteConnection,
    domain: StateDomain,
) -> StoreResult<()> {
    let tenant_ids = sqlx::query_scalar::<_, String>("SELECT id FROM tenants ORDER BY id")
        .fetch_all(&mut *connection)
        .await
        .map_err(StoreError::external)?;
    for tenant_id in tenant_ids {
        bump_state_revision_sqlx(&mut *connection, &tenant_id, domain).await?;
    }
    Ok(())
}

/// Read every domain revision of one tenant with a single range read.
///
/// Missing domains are filled in as `0`; never an error. Persisted identifiers
/// that this build does not know are ignored (they belong to a newer schema).
pub async fn load_state_revisions_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<crate::backend::domain::StateRevisions> {
    let rows = sqlx::query_as::<_, (String, i64)>(SELECT_STATE_REVISIONS)
        .bind(tenant_id)
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    let mut revisions = crate::backend::domain::StateRevisions::new();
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
