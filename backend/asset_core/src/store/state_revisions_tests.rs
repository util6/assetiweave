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

async fn count_domain_rows(pool: &sqlx::SqlitePool, tenant_id: &str, domain: StateDomain) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM state_revisions WHERE tenant_id = ?1 AND domain = ?2")
        .bind(tenant_id)
        .bind(domain.as_str())
        .fetch_one(pool)
        .await
        .expect("count domain revision rows")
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
    assert_eq!(
        count_domain_rows(&pool, TENANT, StateDomain::Conversations).await,
        1,
        "one row per tenant and domain"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reading_a_tenant_without_rows_reports_zero_for_every_domain() {
    let pool = create_test_pool().await;

    let revisions = load_state_revisions_sqlx(&pool, "tenant-never-written")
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
    let baseline = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();

    for _ in 0..25 {
        for domain in StateDomain::ALL {
            bump_state_revision_sqlx(&mut pool.acquire().await.unwrap(), TENANT, domain)
                .await
                .expect("bump domain");
        }
    }

    let domain_rows = count_rows(&pool, TENANT).await;
    assert!(domain_rows <= 6, "fixed-size table, got {domain_rows} rows");
    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    for domain in StateDomain::ALL {
        assert_eq!(revisions.revision(domain), baseline.revision(domain) + 25);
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

fn sample_account(id: &str) -> crate::backend::domain::accounts::Account {
    use crate::backend::domain::accounts::{
        Account, AccountAuthType, AccountDomain, AccountStatus,
    };
    Account {
        id: id.to_string(),
        domain: AccountDomain::Acp,
        provider: "openai".to_string(),
        auth_type: AccountAuthType::ApiKey,
        display_name: format!("fixture {id}"),
        account_identifier: None,
        avatar_url: None,
        status: AccountStatus::Active,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: None,
        created_at: "2026-12-05T00:00:00Z".to_string(),
        updated_at: "2026-12-05T00:00:00Z".to_string(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rolled_back_business_write_never_advances_the_revision() {
    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();

    let mut tx = crate::backend::store::begin_immediate(&pool)
        .await
        .expect("begin tx");
    crate::backend::store::accounts::insert_account_sqlx_tx(
        &mut tx,
        TENANT,
        &sample_account("account-rollback"),
    )
    .await
    .expect("insert account inside tx");
    tx.rollback().await.expect("rollback business write");

    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts),
        "the revision must not advance when the business write rolls back"
    );

    // The same write committed does advance exactly one step.
    let mut tx = crate::backend::store::begin_immediate(&pool)
        .await
        .expect("begin tx");
    crate::backend::store::accounts::insert_account_sqlx_tx(
        &mut tx,
        TENANT,
        &sample_account("account-committed"),
    )
    .await
    .expect("insert account inside tx");
    tx.commit().await.expect("commit business write");

    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts) + 1
    );
    assert_eq!(
        revisions.revision(StateDomain::Conversations),
        baseline.revision(StateDomain::Conversations)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mount_intent_writes_bump_only_asset_sources() {
    use crate::backend::domain::DeploymentStrategy;

    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    crate::backend::store::set_asset_mount_sqlx(
        &pool,
        TENANT,
        "asset-a",
        "profile-a",
        true,
        DeploymentStrategy::SymlinkToSource,
    )
    .await
    .expect("set asset mount");

    let revisions = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::AssetSources),
        baseline.revision(StateDomain::AssetSources) + 1
    );
    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Settings,
        StateDomain::Tenants,
    ] {
        assert_eq!(revisions.revision(domain), baseline.revision(domain));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn bump_state_revision_all_tenants_advances_every_tenant_in_same_tx() {
    let pool = create_test_pool().await;
    sqlx::query(
        "INSERT OR IGNORE INTO tenants (id, slug, name, kind, status, created_at, updated_at)
         VALUES ('tenant-b', 'tenant-b', 'Tenant B', 'local_workspace', 'active', '2026-12-05T00:00:00Z', '2026-12-05T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed second tenant");

    let default_before = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    let other_before = load_state_revisions_sqlx(&pool, "tenant-b").await.unwrap();

    let mut tx = crate::backend::store::begin_immediate(&pool)
        .await
        .expect("begin tx");
    bump_state_revision_all_tenants_sqlx(&mut tx, StateDomain::Adapters)
        .await
        .expect("bump all tenants");
    tx.commit().await.expect("commit");

    let default_after = load_state_revisions_sqlx(&pool, TENANT).await.unwrap();
    let other_after = load_state_revisions_sqlx(&pool, "tenant-b").await.unwrap();
    assert_eq!(
        default_after.revision(StateDomain::Adapters),
        default_before.revision(StateDomain::Adapters) + 1
    );
    assert_eq!(
        other_after.revision(StateDomain::Adapters),
        other_before.revision(StateDomain::Adapters) + 1
    );
    assert_eq!(
        default_after.revision(StateDomain::Conversations),
        default_before.revision(StateDomain::Conversations)
    );
}
