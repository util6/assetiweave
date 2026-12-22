use super::*;
use crate::backend::store::test_support::create_test_pool;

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

    let first = bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        StateDomain::Conversations,
    )
    .await
    .expect("bump conversations");
    let second = bump_state_revision_sqlx(
        &mut pool.acquire().await.unwrap(),
        StateDomain::Conversations,
    )
    .await
    .expect("bump conversations again");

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
    assert_eq!(revisions.entries().count(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_operations_never_grow_the_table_past_one_row_per_domain() {
    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();

    for _ in 0..25 {
        for domain in StateDomain::ALL {
            bump_state_revision_sqlx(&mut pool.acquire().await.unwrap(), domain)
                .await
                .expect("bump domain");
        }
    }

    let domain_rows = count_rows(&pool).await;
    assert!(domain_rows <= 5, "fixed-size table, got {domain_rows} rows");
    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    for domain in StateDomain::ALL {
        assert_eq!(revisions.revision(domain), baseline.revision(domain) + 25);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rolled_back_bump_never_advances_the_revision() {
    let pool = create_test_pool().await;
    bump_state_revision_sqlx(&mut pool.acquire().await.unwrap(), StateDomain::Accounts)
        .await
        .expect("seed bump");

    let mut tx = crate::backend::store::begin_immediate(&pool)
        .await
        .expect("begin tx");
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

#[tokio::test(flavor = "multi_thread")]
async fn mount_intent_writes_bump_only_skills() {
    use crate::backend::domain::DeploymentStrategy;

    let pool = create_test_pool().await;
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, created_at, updated_at)
         VALUES ('source-a', 'source-a', 'local_folder', '/tmp/source-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed skill source");
    sqlx::query(
        "INSERT INTO skills (id, source_id, slug, name, relative_path, stored_path, discovered_at, updated_at)
         VALUES ('asset-a', 'source-a', 'asset-a', 'asset-a', 'asset-a', '/tmp/source-a/asset-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed skill");
    sqlx::query(
        "INSERT INTO skill_mount_targets (id, name, provider_id, strategy, target_dir, created_at, updated_at)
         VALUES ('profile-a', 'Profile A', 'generic', 'symlink_to_source', '/tmp/target-a', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed mount target");
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();
    crate::backend::store::set_asset_mount_sqlx(
        &pool,
        "asset-a",
        "profile-a",
        true,
        DeploymentStrategy::SymlinkToSource,
    )
    .await
    .expect("set asset mount");

    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Skills),
        baseline.revision(StateDomain::Skills) + 1
    );
    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Settings,
    ] {
        assert_eq!(revisions.revision(domain), baseline.revision(domain));
    }
}
