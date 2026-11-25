use super::*;
use crate::backend::store::begin_immediate;
use crate::backend::store::test_support::create_test_pool;

const TENANT: &str = "default";

fn account(id: &str, domain: AccountDomain, provider: &str) -> Account {
    Account {
        id: id.to_string(),
        domain,
        provider: provider.to_string(),
        auth_type: if domain == AccountDomain::Web {
            AccountAuthType::CookieJar
        } else {
            AccountAuthType::ApiKey
        },
        display_name: format!("{provider} {id}"),
        account_identifier: None,
        avatar_url: None,
        status: AccountStatus::Active,
        last_verified_at: None,
        expires_at: None,
        last_error_code: None,
        last_error_message: None,
        metadata_json: None,
        created_at: "2026-11-25T00:00:00Z".to_string(),
        updated_at: "2026-11-25T00:00:00Z".to_string(),
    }
}

fn web_config(account_id: &str, source_id: &str) -> WebSyncAccountConfig {
    WebSyncAccountConfig {
        account_id: account_id.to_string(),
        site_id: "chatgpt-web".to_string(),
        browser_engine: Some(WebBrowserEngine::Chrome),
        browser_binary_stored_path: Some(
            "~/Library/Application Support/Google/Chrome/Google Chrome".to_string(),
        ),
        profile_stored_path: format!("~/.assetiweave/web-profiles/{account_id}"),
        source_id: source_id.to_string(),
        keep_alive_enabled: false,
        keep_alive_interval_hours: 24,
        last_synced_at: None,
    }
}

async fn insert_account_with_config(
    pool: &SqlitePool,
    account: &Account,
    config: Option<&WebSyncAccountConfig>,
) {
    let mut tx = begin_immediate(pool).await.expect("begin");
    insert_account_sqlx_tx(&mut tx, TENANT, account)
        .await
        .expect("insert account");
    if let Some(config) = config {
        insert_web_sync_config_sqlx_tx(&mut tx, TENANT, config)
            .await
            .expect("insert web config");
    }
    tx.commit().await.expect("commit");
}

#[tokio::test]
async fn accounts_are_tenant_scoped_and_filterable() {
    let pool = create_test_pool().await;
    let web = account("acc-web", AccountDomain::Web, "openai");
    let acp = account("acc-acp", AccountDomain::Acp, "openai");
    insert_account_with_config(&pool, &web, Some(&web_config("acc-web", "src-1"))).await;
    insert_account_with_config(&pool, &acp, None).await;

    let all = list_accounts_sqlx(&pool, TENANT, &AccountListFilter::default())
        .await
        .unwrap();
    assert_eq!(all.len(), 2);

    let web_only = list_accounts_sqlx(
        &pool,
        TENANT,
        &AccountListFilter {
            domain: Some(AccountDomain::Web),
            ..AccountListFilter::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(web_only.len(), 1);
    assert_eq!(web_only[0].id, "acc-web");

    let by_site = list_accounts_sqlx(
        &pool,
        TENANT,
        &AccountListFilter {
            site_id: Some("chatgpt-web".to_string()),
            ..AccountListFilter::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(by_site.len(), 1);

    let other_tenant = list_accounts_sqlx(&pool, "other-tenant", &AccountListFilter::default())
        .await
        .unwrap();
    assert!(other_tenant.is_empty());
}

#[tokio::test]
async fn same_provider_supports_multiple_isolated_accounts() {
    let pool = create_test_pool().await;
    let first = account("acc-1", AccountDomain::Web, "openai");
    let mut second = account("acc-2", AccountDomain::Web, "openai");
    second.display_name = "Second workspace".to_string();
    insert_account_with_config(&pool, &first, Some(&web_config("acc-1", "src-1"))).await;
    insert_account_with_config(&pool, &second, Some(&web_config("acc-2", "src-2"))).await;

    let listed = list_accounts_sqlx(
        &pool,
        TENANT,
        &AccountListFilter {
            provider: Some("openai".to_string()),
            ..AccountListFilter::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(listed.len(), 2);
    assert_ne!(
        load_web_sync_config_sqlx(&pool, TENANT, "acc-1")
            .await
            .unwrap()
            .unwrap()
            .profile_stored_path,
        load_web_sync_config_sqlx(&pool, TENANT, "acc-2")
            .await
            .unwrap()
            .unwrap()
            .profile_stored_path
    );
}

#[tokio::test]
async fn one_conversation_source_binds_to_exactly_one_account() {
    let pool = create_test_pool().await;
    let first = account("acc-1", AccountDomain::Web, "openai");
    let second = account("acc-2", AccountDomain::Web, "openai");
    insert_account_with_config(&pool, &first, Some(&web_config("acc-1", "shared-source"))).await;
    insert_account_with_config(&pool, &second, None).await;

    let mut tx = begin_immediate(&pool).await.expect("begin");
    let error =
        insert_web_sync_config_sqlx_tx(&mut tx, TENANT, &web_config("acc-2", "shared-source"))
            .await
            .expect_err("duplicate source binding must be rejected");
    drop(tx);
    assert!(error.to_string().to_lowercase().contains("unique"));
    assert!(
        find_web_sync_config_by_source_sqlx(&pool, TENANT, "shared-source")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn deleting_account_cascades_web_config_and_updates_status() {
    let pool = create_test_pool().await;
    let mut web = account("acc-web", AccountDomain::Web, "openai");
    insert_account_with_config(&pool, &web, Some(&web_config("acc-web", "src-1"))).await;

    web.status = AccountStatus::NeedsReauth;
    web.last_error_code = Some("credentials_missing".to_string());
    web.updated_at = "2026-11-25T01:00:00Z".to_string();
    let mut tx = begin_immediate(&pool).await.expect("begin");
    update_account_sqlx_tx(&mut tx, TENANT, &web)
        .await
        .expect("update account");
    tx.commit().await.expect("commit");
    let reloaded = load_account_sqlx(&pool, TENANT, "acc-web")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reloaded.status, AccountStatus::NeedsReauth);
    assert_eq!(
        reloaded.last_error_code.as_deref(),
        Some("credentials_missing")
    );

    let mut tx = begin_immediate(&pool).await.expect("begin");
    delete_account_sqlx_tx(&mut tx, TENANT, "acc-web")
        .await
        .expect("delete account");
    tx.commit().await.expect("commit");

    assert!(load_account_sqlx(&pool, TENANT, "acc-web")
        .await
        .unwrap()
        .is_none());
    assert!(load_web_sync_config_sqlx(&pool, TENANT, "acc-web")
        .await
        .unwrap()
        .is_none());
}

/// #260 的迁移脚本必须可重放：`IF NOT EXISTS` 保证重复执行不报错、不清空既有账号。
#[tokio::test]
async fn account_migration_replay_is_idempotent_and_preserves_rows() {
    let pool = create_test_pool().await;
    let migration = include_str!("../../../migrations/20261125123001_unified_account_center.sql");
    let web = account("acc-replay", AccountDomain::Web, "openai");
    insert_account_with_config(&pool, &web, Some(&web_config("acc-replay", "src-replay"))).await;

    for _ in 0..2 {
        sqlx::raw_sql(migration)
            .execute(&pool)
            .await
            .expect("replay account migration");
    }

    assert_eq!(
        load_account_sqlx(&pool, TENANT, "acc-replay")
            .await
            .unwrap()
            .expect("account survives replay")
            .id,
        "acc-replay"
    );
    assert!(load_web_sync_config_sqlx(&pool, TENANT, "acc-replay")
        .await
        .unwrap()
        .is_some());
}
