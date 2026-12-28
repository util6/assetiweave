use super::*;
use crate::db::test_support::create_test_pool;

async fn count_rows(pool: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM state_revisions")
        .fetch_one(pool)
        .await
        .expect("count revision rows")
}

async fn count_domain_rows(pool: &sqlx::SqlitePool, domain: StateDomain) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM state_revisions WHERE domain = ?1")
        .bind(domain.as_str())
        .fetch_one(pool)
        .await
        .expect("count domain revision rows")
}

#[tokio::test(flavor = "multi_thread")]
async fn bumping_a_domain_creates_one_row_per_domain() {
    let pool = create_test_pool().await;

    let mut tx1 = crate::db::begin_immediate(&pool).await.expect("begin tx1");
    let first = bump_state_revision_sqlx(&mut tx1, StateDomain::Conversations)
        .await
        .expect("bump conversations");
    tx1.commit().await.expect("commit tx1");

    let mut tx2 = crate::db::begin_immediate(&pool).await.expect("begin tx2");
    let second = bump_state_revision_sqlx(&mut tx2, StateDomain::Conversations)
        .await
        .expect("bump conversations again");
    tx2.commit().await.expect("commit tx2");

    assert_eq!(first, 1, "first bump moves the revision from 0 to 1");
    assert_eq!(second, 2, "second bump increments the existing row");
    assert_eq!(
        count_domain_rows(&pool, StateDomain::Conversations).await,
        1,
        "one row per domain"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_unwritten_domains_reports_zero_for_every_domain() {
    let pool = create_test_pool().await;
    sqlx::query("DELETE FROM state_revisions")
        .execute(&pool)
        .await
        .expect("clear seeded state revisions");

    let revisions = load_state_revisions_sqlx(&pool)
        .await
        .expect("empty revisions must not be an error");

    assert_eq!(revisions.revision(StateDomain::Conversations), 0);
    assert_eq!(revisions.revision(StateDomain::Adapters), 0);
    assert_eq!(revisions.revision(StateDomain::Accounts), 0);
    assert_eq!(revisions.revision(StateDomain::Skills), 0);
    assert_eq!(revisions.revision(StateDomain::Settings), 0);
    assert_eq!(revisions.revision(StateDomain::Orchestration), 0);
    assert_eq!(revisions.entries().count(), StateDomain::COUNT);
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_operations_never_grow_the_table_past_one_row_per_domain() {
    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();

    for _ in 0..25 {
        let mut tx = crate::db::begin_immediate(&pool).await.expect("begin tx");
        for domain in StateDomain::ALL {
            bump_state_revision_sqlx(&mut tx, domain)
                .await
                .expect("bump domain");
        }
        tx.commit().await.expect("commit tx");
    }

    let domain_rows = count_rows(&pool).await;
    assert!(
        domain_rows <= StateDomain::COUNT as i64,
        "fixed-size table, got {domain_rows} rows"
    );
    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    for domain in StateDomain::ALL {
        assert_eq!(revisions.revision(domain), baseline.revision(domain) + 25);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rolled_back_bump_never_advances_the_revision() {
    let pool = create_test_pool().await;
    let mut seed_tx = crate::db::begin_immediate(&pool)
        .await
        .expect("begin seed tx");
    bump_state_revision_sqlx(&mut seed_tx, StateDomain::Accounts)
        .await
        .expect("seed bump");
    seed_tx.commit().await.expect("commit seed tx");

    let mut tx = crate::db::begin_immediate(&pool).await.expect("begin tx");
    bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
        .await
        .expect("bump inside tx");
    tx.rollback().await.expect("rollback");

    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        1,
        "a rolled back business write must not advance the revision"
    );
}
