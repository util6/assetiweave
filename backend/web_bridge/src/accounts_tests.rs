//! Single-transaction + single-revision-bump guarantees for companion account
//! resolution (`resolve_or_create_companion_account`).

use super::resolve_or_create_companion_account;
use crate::test_support::{
    create_companion_account, open_test_bridge, register_enabled_web_adapter, TEST_SITE_ID,
};
use ::accounts::{AccountAuthType, AccountDomain, AccountSetEnabledParams, AccountStatus};
use asset_core::application::AppError;

#[tokio::test]
async fn create_companion_account_writes_all_three_rows_and_bumps_accounts_exactly_once() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let accounts_before = bridge.accounts_revision().await;
    let conversations_before = bridge.conversations_revision().await;

    let account = resolve_or_create_companion_account(
        &bridge.service,
        TEST_SITE_ID,
        "  alice@example.com ",
        Some("Alice"),
        Some("https://example.test/avatar.png"),
    )
    .await
    .expect("resolve or create companion account");

    assert_eq!(account.domain, AccountDomain::Web);
    assert_eq!(account.auth_type, AccountAuthType::CompanionBridge);
    assert_eq!(account.status, AccountStatus::Active);
    assert_eq!(
        account.account_identifier.as_deref(),
        Some("alice@example.com")
    );
    assert_eq!(
        bridge.accounts_revision().await,
        accounts_before + 1,
        "account creation must bump StateDomain::Accounts exactly once (+1, never +2)"
    );
    assert_eq!(
        bridge.conversations_revision().await,
        conversations_before,
        "account creation alone must not bump StateDomain::Conversations"
    );

    let account_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts WHERE id = ?1")
        .bind(&account.id)
        .fetch_one(bridge.pool())
        .await
        .expect("count accounts");
    let config_rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM web_sync_account_configs WHERE account_id = ?1")
            .bind(&account.id)
            .fetch_one(bridge.pool())
            .await
            .expect("count web sync configs");
    let stream_rows: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_streams WHERE id = \
         (SELECT source_id FROM web_sync_account_configs WHERE account_id = ?1)",
    )
    .bind(&account.id)
    .fetch_one(bridge.pool())
    .await
    .expect("count conversation streams");
    assert_eq!(account_rows, 1);
    assert_eq!(config_rows, 1);
    assert_eq!(stream_rows, 1);
}

#[tokio::test]
async fn existing_account_refresh_bumps_accounts_once_only_when_identity_changes() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "bob@example.com").await;
    let baseline = bridge.accounts_revision().await;

    let unchanged = resolve_or_create_companion_account(
        &bridge.service,
        TEST_SITE_ID,
        "bob@example.com",
        Some("bob@example.com"),
        None,
    )
    .await
    .expect("idempotent resolve");
    assert_eq!(unchanged.id, account.id);
    assert_eq!(
        bridge.accounts_revision().await,
        baseline,
        "an unchanged identity refresh must not bump state_revisions"
    );

    let renamed = resolve_or_create_companion_account(
        &bridge.service,
        TEST_SITE_ID,
        "BOB@example.com",
        Some("Bob Renamed"),
        None,
    )
    .await
    .expect("refresh identity");
    assert_eq!(renamed.id, account.id);
    assert_eq!(renamed.display_name, "Bob Renamed");
    assert_eq!(
        bridge.accounts_revision().await,
        baseline + 1,
        "an identity refresh must bump StateDomain::Accounts exactly once"
    );

    let total_accounts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts")
        .fetch_one(bridge.pool())
        .await
        .expect("count accounts");
    assert_eq!(total_accounts, 1, "matching is case-insensitive idempotent");
}

#[tokio::test]
async fn refresh_never_reenables_a_disabled_account() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "carol@example.com").await;
    bridge
        .service
        .accounts
        .set_account_enabled(AccountSetEnabledParams {
            account_id: account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");
    let baseline = bridge.accounts_revision().await;

    let refreshed = resolve_or_create_companion_account(
        &bridge.service,
        TEST_SITE_ID,
        "carol@example.com",
        Some("Carol New Name"),
        None,
    )
    .await
    .expect("refresh disabled account");
    assert_eq!(refreshed.id, account.id);
    assert_eq!(refreshed.display_name, "Carol New Name");
    assert_eq!(
        refreshed.status,
        AccountStatus::Disabled,
        "a manually disabled account must never be flipped back to Active"
    );
    assert_eq!(bridge.accounts_revision().await, baseline + 1);
}

#[tokio::test]
async fn unknown_site_and_empty_identifiers_are_rejected() {
    let bridge = open_test_bridge().await;

    let missing_adapter = resolve_or_create_companion_account(
        &bridge.service,
        "unknown-site",
        "dave@example.com",
        None,
        None,
    )
    .await
    .expect_err("adapter must exist in conversation_adapters");
    assert!(
        matches!(missing_adapter, AppError::NotFound(_)),
        "unexpected error: {missing_adapter:?}"
    );

    let empty_site =
        resolve_or_create_companion_account(&bridge.service, "   ", "dave@example.com", None, None)
            .await
            .expect_err("empty site_id must be rejected");
    assert!(matches!(empty_site, AppError::Validation(_)));

    let empty_identifier =
        resolve_or_create_companion_account(&bridge.service, TEST_SITE_ID, "  ", None, None)
            .await
            .expect_err("empty identifier must be rejected");
    assert!(matches!(empty_identifier, AppError::Validation(_)));
}
