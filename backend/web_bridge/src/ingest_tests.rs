//! Single-transaction ingest and exact-once revision bump guarantees for
//! `/v1/ext/ingest` (`persist_companion_ingest`).

use super::companion_cursor;
use crate::protocol::{IngestAccount, IngestRequest};
use crate::test_support::{
    create_companion_account, load_account_source, open_test_bridge, register_enabled_web_adapter,
    test_session, TEST_SITE_ID,
};
use ::accounts::{AccountSetEnabledParams, AccountStatus};
use asset_core::application::AppError;
use serde_json::json;

async fn count_web_sessions(bridge: &crate::test_support::TestBridge) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM web_record_sessions")
        .fetch_one(bridge.pool())
        .await
        .expect("count web_record_sessions")
}

#[tokio::test]
async fn ingest_persists_cursor_and_bumps_both_domains_exactly_once() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "alice@example.com").await;
    let (_config, source) = load_account_source(&bridge, &account.id).await;

    let accounts_before = bridge.accounts_revision().await;
    let conversations_before = bridge.conversations_revision().await;
    let session = test_session("c_1", "fp-1");
    let cursor = json!({"max_updated_at": "2026-12-10T00:00:00Z", "version": 1});

    let result = bridge
        .service
        .persist_companion_ingest(&account.id, &source, &[session], Some(&cursor))
        .await
        .expect("persist companion ingest");

    assert_eq!(result.session_count, 1);
    assert_eq!(result.changed_session_count, 1);
    assert_eq!(result.skipped_session_count, 0);
    assert_eq!(
        bridge.accounts_revision().await,
        accounts_before + 1,
        "ingest must bump StateDomain::Accounts exactly once (+1, never +2)"
    );
    assert_eq!(
        bridge.conversations_revision().await,
        conversations_before + 1,
        "ingest must bump StateDomain::Conversations exactly once (+1, never +2)"
    );
    assert_eq!(count_web_sessions(&bridge).await, 1);

    let reloaded = ::conversations::load_source(bridge.pool(), &source.id)
        .await
        .expect("reload source")
        .expect("source exists");
    assert_eq!(
        companion_cursor(&reloaded),
        Some(cursor.clone()),
        "cursor must be persisted into conversation_streams.config_json in the same transaction"
    );

    let config = ::accounts::store::load_web_sync_config_sqlx(bridge.pool(), &account.id)
        .await
        .expect("load web sync config")
        .expect("config exists");
    assert!(
        config.last_synced_at.is_some(),
        "web_sync_account_configs.last_synced_at must be updated"
    );
    let stored = ::accounts::store::load_account_sqlx(bridge.pool(), &account.id)
        .await
        .expect("load account")
        .expect("account exists");
    assert_eq!(stored.status, AccountStatus::Active);
    assert!(stored.last_verified_at.is_some());
    assert!(stored.last_error_code.is_none());
    assert!(stored.last_error_message.is_none());
}

#[tokio::test]
async fn skipped_ingest_bumps_only_accounts_and_never_conversations() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "bob@example.com").await;
    let (_config, source) = load_account_source(&bridge, &account.id).await;

    let session = test_session("c_same", "fp-same");
    bridge
        .service
        .persist_companion_ingest(
            &account.id,
            &source,
            std::slice::from_ref(&session),
            Some(&json!({"max_updated_at": "2026-12-10T00:00:00Z"})),
        )
        .await
        .expect("first ingest");

    let accounts_before = bridge.accounts_revision().await;
    let conversations_before = bridge.conversations_revision().await;

    let second = bridge
        .service
        .persist_companion_ingest(
            &account.id,
            &source,
            &[session],
            Some(&json!({"max_updated_at": "2026-12-11T00:00:00Z"})),
        )
        .await
        .expect("second ingest");

    assert_eq!(second.changed_session_count, 0);
    assert_eq!(second.skipped_session_count, 1);
    assert_eq!(
        bridge.accounts_revision().await,
        accounts_before + 1,
        "accounts revision is bumped exactly once per commit"
    );
    assert_eq!(
        bridge.conversations_revision().await,
        conversations_before,
        "no changed web-record session means no conversations bump"
    );
    assert_eq!(count_web_sessions(&bridge).await, 1);
}

#[tokio::test]
async fn ingest_with_new_session_and_no_cursor_still_bumps_each_domain_once() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "dave@example.com").await;
    let (_config, source) = load_account_source(&bridge, &account.id).await;
    let accounts_before = bridge.accounts_revision().await;
    let conversations_before = bridge.conversations_revision().await;

    let result = bridge
        .service
        .persist_companion_ingest(
            &account.id,
            &source,
            &[test_session("c_new", "fp-new")],
            None,
        )
        .await
        .expect("persist ingest without cursor");

    assert_eq!(result.changed_session_count, 1);
    assert_eq!(bridge.accounts_revision().await, accounts_before + 1);
    assert_eq!(
        bridge.conversations_revision().await,
        conversations_before + 1
    );
    let reloaded = ::conversations::load_source(bridge.pool(), &source.id)
        .await
        .expect("reload source")
        .expect("source exists");
    assert_eq!(
        companion_cursor(&reloaded),
        None,
        "no cursor in the request must leave config_json untouched"
    );
    assert_eq!(count_web_sessions(&bridge).await, 1);
}

fn ingest_request(site_id: &str, identifier: &str) -> IngestRequest {
    IngestRequest {
        task_id: None,
        site_id: site_id.to_string(),
        account: IngestAccount {
            account_identifier: identifier.to_string(),
            display_name: None,
            avatar_url: None,
        },
        sessions: Vec::new(),
        cursor: None,
    }
}

#[tokio::test]
async fn ingest_entrypoint_rejects_empty_site_and_disabled_plugin() {
    let bridge = open_test_bridge().await;

    let empty_site = bridge
        .service
        .ingest_web_companion_sessions(&ingest_request("  ", "alice@example.com"))
        .await
        .expect_err("empty site_id must be rejected");
    assert!(matches!(empty_site, AppError::Validation(_)));

    let disabled_plugin = bridge
        .service
        .ingest_web_companion_sessions(&ingest_request(TEST_SITE_ID, "alice@example.com"))
        .await
        .expect_err("disabled plugin must reject ingest");
    assert!(
        matches!(disabled_plugin, AppError::Conflict(_)),
        "unexpected error: {disabled_plugin:?}"
    );
    assert!(disabled_plugin.to_string().contains("plugin_disabled"));
    assert_eq!(
        count_web_sessions(&bridge).await,
        0,
        "rejected ingests must not write any session rows"
    );
}

#[tokio::test]
async fn ingest_entrypoint_refuses_disabled_account_and_keeps_it_disabled() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "erin@example.com").await;
    bridge
        .service
        .accounts
        .set_account_enabled(AccountSetEnabledParams {
            account_id: account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");

    let error = bridge
        .service
        .ingest_web_companion_sessions(&ingest_request(TEST_SITE_ID, "erin@example.com"))
        .await
        .expect_err("a disabled companion account must refuse ingest");
    assert!(
        matches!(error, AppError::Conflict(_)),
        "unexpected error: {error:?}"
    );
    assert!(error.to_string().contains("account_disabled"));

    let stored = ::accounts::store::load_account_sqlx(bridge.pool(), &account.id)
        .await
        .expect("load account")
        .expect("account exists");
    assert_eq!(stored.status, AccountStatus::Disabled);
    assert_eq!(count_web_sessions(&bridge).await, 0);
}
