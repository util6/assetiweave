use super::*;
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "default";

async fn count_rows(pool: &sqlx::SqlitePool, tenant_id: &str) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM state_revisions WHERE tenant_id = ?1")
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("count revision rows")
}

#[tokio::test(flavor = "multi_thread")]
async fn bumping_a_domain_creates_one_row_per_tenant_and_domain() {
    let pool = create_test_pool().await;

    let first = bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        TENANT,
        StateDomain::Conversations,
    )
    .await
    .expect("bump conversations");
    let second = bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        TENANT,
        StateDomain::Conversations,
    )
    .await
    .expect("bump conversations again");

    assert_eq!(first, 1, "first bump moves the revision from 0 to 1");
    assert_eq!(second, 2, "second bump increments the existing row");
    assert_eq!(count_rows(&pool, TENANT).await, 1, "one row per domain");
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_a_tenant_without_rows_reports_zero_for_every_domain() {
    let pool = create_test_pool().await;

    let revisions = load_state_revisions_sqlx(&pool, TENANT)
        .await
        .expect("a tenant without revisions must not be an error");

    assert_eq!(revisions.revision(StateDomain::Conversations), 0);
    assert_eq!(revisions.revision(StateDomain::Adapters), 0);
    assert_eq!(revisions.revision(StateDomain::Accounts), 0);
    assert_eq!(revisions.revision(StateDomain::AssetSources), 0);
    assert_eq!(revisions.revision(StateDomain::Settings), 0);
    assert_eq!(revisions.revision(StateDomain::Tenants), 0);
    assert_eq!(revisions.entries().count(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_returns_every_domain_and_only_the_requested_tenant() {
    let pool = create_test_pool().await;

    bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        TENANT,
        StateDomain::Settings,
    )
    .await
    .expect("bump settings");
    bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        "tenant-b",
        StateDomain::Adapters,
    )
    .await
    .expect("bump adapters for another tenant");

    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    assert_eq!(revisions.revision(StateDomain::Settings), 1);
    assert_eq!(revisions.revision(StateDomain::Adapters), 0);
    assert_eq!(revisions.entries().count(), 6);

    let other = load_state_revisions_sqlx(&pool, "tenant-b").await.unwrap();
    assert_eq!(other.revision(StateDomain::Adapters), 1);
    assert_eq!(other.revision(StateDomain::Settings), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_operations_never_grow_the_table_past_one_row_per_domain() {
    let pool = create_test_pool().await;

    for _ in 0..25 {
        for domain in StateDomain::ALL {
            bump_state_revision_sqlx(&mut pool.acquire().await.unwrap(), TENANT, domain)
                .await
                .expect("bump domain");
        }
    }

    assert_eq!(count_rows(&pool, TENANT).await, 6, "fixed-size table");
    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    for domain in StateDomain::ALL {
        assert_eq!(revisions.revision(domain), 25);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rolled_back_bump_never_advances_the_revision() {
    let pool = create_test_pool().await;
    bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        TENANT,
        StateDomain::Accounts,
    )
    .await
    .expect("seed bump");

    let mut tx = crate::backend::store::begin_immediate(&pool)
        .await
        .expect("begin tx");
    bump_state_revision_sqlx(&mut tx, TENANT, StateDomain::Accounts)
        .await
        .expect("bump inside tx");
    tx.rollback().await.expect("rollback");

    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        1,
        "a rolled back business write must not advance the revision"
    );
}
