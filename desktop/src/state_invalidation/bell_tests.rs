use super::RevisionBell;
use crate::backend::domain::StateDomain;
use crate::backend::store::{bump_state_revision_sqlx, open_migrated_pool};
use sqlx::SqlitePool;
use tempfile::TempDir;

const TENANT: &str = "tenant-bell";

async fn temp_database() -> (TempDir, SqlitePool) {
    let directory = tempfile::tempdir().expect("temp dir");
    let pool = open_migrated_pool(&directory.path().join("app.db"))
        .await
        .expect("migrated pool");
    (directory, pool)
}

async fn bump(pool: &SqlitePool, domain: StateDomain) {
    let mut connection = pool.acquire().await.expect("connection");
    let mut transaction = sqlx::Connection::begin(&mut *connection)
        .await
        .expect("transaction");
    bump_state_revision_sqlx(&mut transaction, TENANT, domain)
        .await
        .expect("bump");
    transaction.commit().await.expect("commit");
}

#[tokio::test]
async fn missing_tenant_reads_as_all_zeroes() {
    let (directory, pool) = temp_database().await;
    let bell = RevisionBell::open_read_only(&directory.path().join("app.db")).expect("bell");

    let revisions = bell.read_revisions("never-written").expect("read");

    for (domain, revision) in revisions.entries() {
        assert_eq!(revision, 0, "{domain} must read as 0 for an unknown tenant");
    }
    pool.close().await;
}

#[tokio::test]
async fn reads_exactly_the_persisted_domains() {
    let (directory, pool) = temp_database().await;
    bump(&pool, StateDomain::Conversations).await;
    bump(&pool, StateDomain::Conversations).await;
    bump(&pool, StateDomain::Settings).await;

    let bell = RevisionBell::open_read_only(&directory.path().join("app.db")).expect("bell");
    let revisions = bell.read_revisions(TENANT).expect("read");

    assert_eq!(revisions.revision(StateDomain::Conversations), 2);
    assert_eq!(revisions.revision(StateDomain::Settings), 1);
    assert_eq!(revisions.revision(StateDomain::Adapters), 0);
    pool.close().await;
}

#[tokio::test]
async fn unknown_persisted_domains_are_ignored_not_fatal() {
    let (directory, pool) = temp_database().await;
    sqlx::query(
        "INSERT INTO state_revisions (tenant_id, domain, revision, updated_at) VALUES (?1, ?2, 4, 'now')",
    )
    .bind(TENANT)
    .bind("a_domain_from_a_newer_build")
    .execute(&pool)
    .await
    .expect("insert");

    let bell = RevisionBell::open_read_only(&directory.path().join("app.db")).expect("bell");
    let revisions = bell.read_revisions(TENANT).expect("read");

    assert_eq!(revisions.revision(StateDomain::Conversations), 0);
    assert_eq!(revisions.entries().count(), StateDomain::COUNT);
    pool.close().await;
}

#[tokio::test]
async fn data_version_moves_only_when_another_connection_commits() {
    let (directory, pool) = temp_database().await;
    let db_path = directory.path().join("app.db");
    let bell = RevisionBell::open_read_only(&db_path).expect("bell");
    let baseline = bell.data_version().expect("data_version");

    // Own reads must never disturb the generation.
    let _ = bell.read_revisions(TENANT).expect("read");
    let _ = bell.read_revisions(TENANT).expect("read");
    assert_eq!(bell.data_version().expect("data_version"), baseline);

    bump(&pool, StateDomain::Conversations).await;
    let after_bump = bell.data_version().expect("data_version");
    assert!(
        after_bump > baseline,
        "a commit by the shared pool must move data_version ({baseline} -> {after_bump})"
    );

    // A no-op read transaction on a second pool connection must not move it either.
    let _ = sqlx::query("SELECT count(*) FROM state_revisions")
        .execute(&pool)
        .await
        .expect("read");
    assert_eq!(bell.data_version().expect("data_version"), after_bump);

    pool.close().await;
}

#[tokio::test]
async fn the_doorbell_connection_is_read_only() {
    let (directory, pool) = temp_database().await;
    let bell = RevisionBell::open_read_only(&directory.path().join("app.db")).expect("bell");

    let write = sqlx::query("INSERT INTO state_revisions (tenant_id, domain, revision, updated_at) VALUES ('x','conversations',1,'now')")
        .execute(&pool)
        .await;
    assert!(write.is_ok(), "the writer pool still writes");

    // The host must be structurally incapable of writing through this channel.
    let connection = bell.connection;
    let refused = connection.execute(
        "INSERT INTO state_revisions (tenant_id, domain, revision, updated_at) VALUES ('y','conversations',1,'now')",
        [],
    );
    assert!(refused.is_err(), "read-only connection must reject writes");

    pool.close().await;
}
