use super::*;
use crate::test_support::create_test_pool;
use crate::WebSyncSourceRebindHook;
use asset_core::contracts::StateDomain;
use asset_core::db::{
    begin_immediate, bump_state_revision_sqlx, load_state_revisions_sqlx, SourceIdRebindHook,
};
use std::collections::HashSet;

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
    insert_account_tx(&mut tx, account)
        .await
        .expect("insert account");
    if let Some(config) = config {
        insert_web_sync_config_tx(&mut tx, config)
            .await
            .expect("insert web config");
    }
    tx.commit().await.expect("commit");
}

#[tokio::test]
async fn accounts_are_filterable() {
    let pool = create_test_pool().await;
    let web = account("acc-web", AccountDomain::Web, "openai");
    let acp = account("acc-acp", AccountDomain::Acp, "openai");
    insert_account_with_config(&pool, &web, Some(&web_config("acc-web", "src-1"))).await;
    insert_account_with_config(&pool, &acp, None).await;

    let all = list_accounts_sqlx(&pool, &AccountListFilter::default())
        .await
        .unwrap();
    assert_eq!(all.len(), 2);

    let web_only = list_accounts_sqlx(
        &pool,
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
        &AccountListFilter {
            site_id: Some("chatgpt-web".to_string()),
            ..AccountListFilter::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(by_site.len(), 1);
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
        &AccountListFilter {
            provider: Some("openai".to_string()),
            ..AccountListFilter::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(listed.len(), 2);
    assert_ne!(
        load_web_sync_config_sqlx(&pool, "acc-1")
            .await
            .unwrap()
            .unwrap()
            .profile_stored_path,
        load_web_sync_config_sqlx(&pool, "acc-2")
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
    let error = insert_web_sync_config_tx(&mut tx, &web_config("acc-2", "shared-source"))
        .await
        .expect_err("duplicate source binding must be rejected");
    drop(tx);
    assert!(error.to_string().to_lowercase().contains("unique"));
    assert!(find_web_sync_config_by_source_sqlx(&pool, "shared-source")
        .await
        .unwrap()
        .is_some());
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
    update_account_tx(&mut tx, &web)
        .await
        .expect("update account");
    tx.commit().await.expect("commit");
    let reloaded = load_account_sqlx(&pool, "acc-web").await.unwrap().unwrap();
    assert_eq!(reloaded.status, AccountStatus::NeedsReauth);
    assert_eq!(
        reloaded.last_error_code.as_deref(),
        Some("credentials_missing")
    );

    let mut tx = begin_immediate(&pool).await.expect("begin");
    assert!(
        delete_account_tx(&mut tx, "acc-web")
            .await
            .expect("delete account"),
        "deleting an existing account row reports true"
    );
    tx.commit().await.expect("commit");

    assert!(load_account_sqlx(&pool, "acc-web").await.unwrap().is_none());
    assert!(load_web_sync_config_sqlx(&pool, "acc-web")
        .await
        .unwrap()
        .is_none());
}

#[tokio::test]
async fn delete_account_tx_reports_whether_a_row_was_deleted() {
    let pool = create_test_pool().await;
    let web = account("acc-del", AccountDomain::Web, "openai");
    insert_account_with_config(&pool, &web, Some(&web_config("acc-del", "src-del"))).await;

    let mut tx = begin_immediate(&pool).await.expect("begin");
    assert!(delete_account_tx(&mut tx, "acc-del")
        .await
        .expect("delete existing"));
    assert!(!delete_account_tx(&mut tx, "acc-del")
        .await
        .expect("delete already deleted"));
    assert!(!delete_account_tx(&mut tx, "acc-missing")
        .await
        .expect("delete missing"));
    tx.commit().await.expect("commit");
    assert!(load_account_sqlx(&pool, "acc-del").await.unwrap().is_none());
}

#[tokio::test]
async fn tx_primitives_never_bump_state_revisions_themselves() {
    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();
    let web = account("acc-prim", AccountDomain::Web, "openai");

    let mut tx = begin_immediate(&pool).await.expect("begin");
    insert_account_tx(&mut tx, &web)
        .await
        .expect("insert account");
    insert_web_sync_config_tx(&mut tx, &web_config("acc-prim", "src-prim"))
        .await
        .expect("insert web config");
    tx.commit().await.expect("commit");
    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts),
        "insert_account_tx / insert_web_sync_config_tx must not bump revisions"
    );

    let mut updated = web.clone();
    updated.display_name = "Renamed".to_string();
    let mut tx = begin_immediate(&pool).await.expect("begin");
    update_account_tx(&mut tx, &updated)
        .await
        .expect("update account");
    tx.commit().await.expect("commit");
    assert_eq!(
        load_state_revisions_sqlx(&pool)
            .await
            .unwrap()
            .revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts),
        "update_account_tx must not bump revisions"
    );

    let mut tx = begin_immediate(&pool).await.expect("begin");
    assert!(delete_account_tx(&mut tx, "acc-prim")
        .await
        .expect("delete account"));
    tx.commit().await.expect("commit");
    assert_eq!(
        load_state_revisions_sqlx(&pool)
            .await
            .unwrap()
            .revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts),
        "delete_account_tx must not bump revisions"
    );
}

#[tokio::test]
async fn rolled_back_business_write_never_advances_accounts_revision() {
    let pool = create_test_pool().await;
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();

    let mut tx = begin_immediate(&pool).await.expect("begin");
    insert_account_tx(
        &mut tx,
        &account("account-rollback", AccountDomain::Acp, "openai"),
    )
    .await
    .expect("insert account inside tx");
    bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
        .await
        .expect("bump inside tx");
    tx.rollback().await.expect("rollback business write");

    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts),
        "the revision must not advance when the business write rolls back"
    );

    let mut tx = begin_immediate(&pool).await.expect("begin");
    insert_account_tx(
        &mut tx,
        &account("account-committed", AccountDomain::Acp, "openai"),
    )
    .await
    .expect("insert account inside tx");
    bump_state_revision_sqlx(&mut tx, StateDomain::Accounts)
        .await
        .expect("bump inside tx");
    tx.commit().await.expect("commit business write");

    let revisions = load_state_revisions_sqlx(&pool).await.unwrap();
    assert_eq!(
        revisions.revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts) + 1,
        "one committed account write bumps accounts exactly once"
    );
    for domain in [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Skills,
        StateDomain::Settings,
    ] {
        assert_eq!(revisions.revision(domain), baseline.revision(domain));
    }
}

#[tokio::test]
async fn web_sync_source_rebind_hook_rebinds_rows_and_bumps_accounts_exactly_once() {
    let pool = create_test_pool().await;
    let web = account("acc-rebind", AccountDomain::Web, "openai");
    let config = web_config("acc-rebind", "chatgpt-web-util6-polluted");
    insert_account_with_config(&pool, &web, Some(&config)).await;
    let baseline = load_state_revisions_sqlx(&pool).await.unwrap();
    let old_source_ids: HashSet<String> = ["chatgpt-web-util6-polluted".to_string()]
        .into_iter()
        .collect();

    let mut tx = begin_immediate(&pool).await.expect("begin");
    let domain = WebSyncSourceRebindHook
        .on_chatgpt_sources_rebound(&mut tx, &old_source_ids, "chatgpt-web-export")
        .await
        .expect("rebind web sync source ids");
    assert_eq!(domain, Some(StateDomain::Accounts));
    if let Some(domain) = domain {
        bump_state_revision_sqlx(&mut tx, domain)
            .await
            .expect("bump accounts");
    }
    tx.commit().await.expect("commit");

    let rebound = load_web_sync_config_sqlx(&pool, "acc-rebind")
        .await
        .unwrap()
        .expect("web sync config");
    assert_eq!(rebound.source_id, "chatgpt-web-export");
    assert_eq!(
        load_state_revisions_sqlx(&pool)
            .await
            .unwrap()
            .revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts) + 1,
        "rebinding existing rows bumps accounts exactly once"
    );

    // A second pass that matches nothing must return None and leave the revision untouched.
    let mut tx = begin_immediate(&pool).await.expect("begin");
    let domain = WebSyncSourceRebindHook
        .on_chatgpt_sources_rebound(&mut tx, &old_source_ids, "chatgpt-web-export")
        .await
        .expect("no-op rebind");
    assert_eq!(domain, None);
    tx.commit().await.expect("commit");
    assert_eq!(
        load_state_revisions_sqlx(&pool)
            .await
            .unwrap()
            .revision(StateDomain::Accounts),
        baseline.revision(StateDomain::Accounts) + 1,
        "no-op rebind must bump accounts +0"
    );
}
