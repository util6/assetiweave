//! Poll scheduling, sync-config projection and task settlement assertions.

use super::POLL_WAIT_TIMEOUT;
use crate::protocol::{DiscoveredAccount, PollRequest, TaskResultRequest};
use crate::state::{CompanionSyncTask, CompanionTaskSettlementStatus};
use crate::test_support::{
    create_companion_account, open_test_bridge, register_enabled_web_adapter, TEST_SITE_ID,
};
use ::accounts::AccountSetEnabledParams;
use asset_core::application::AppError;
use std::time::Duration;

fn task(task_id: &str) -> CompanionSyncTask {
    CompanionSyncTask {
        task_id: task_id.to_string(),
        site_ids: vec![TEST_SITE_ID.to_string()],
        account_identifiers: None,
        mode: "incremental".to_string(),
    }
}

fn poll_request(mode: &str, supported_sites: &[&str]) -> PollRequest {
    PollRequest {
        poll_mode: Some(mode.to_string()),
        supported_sites: supported_sites
            .iter()
            .map(|site| (*site).to_string())
            .collect(),
        inflight_task_ids: Vec::new(),
        discovered_accounts: None,
    }
}

#[tokio::test]
async fn sync_config_lists_enabled_sites_cursors_and_disabled_accounts() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let account = create_companion_account(&bridge, "alice@example.com").await;
    bridge.service.web_bridge.state().set_resident_active(true);

    let full = bridge
        .service
        .web_companion_sync_config()
        .await
        .expect("full sync config");
    assert_eq!(full.enabled_sites, vec![TEST_SITE_ID.to_string()]);
    assert!(full.disabled_accounts.is_empty());
    assert_eq!(full.cursors.len(), 1);
    assert_eq!(full.cursors[0].site_id, TEST_SITE_ID);
    assert_eq!(full.cursors[0].account_identifier, "alice@example.com");
    assert!(full.cursors[0].cursor.is_none());

    let narrowed = bridge
        .service
        .web_companion_sync_config_for_sites(Some(&["other-site".to_string()]))
        .await
        .expect("narrowed sync config");
    assert!(narrowed.enabled_sites.is_empty());
    assert!(narrowed.cursors.is_empty());

    bridge
        .service
        .accounts
        .set_account_enabled(AccountSetEnabledParams {
            account_id: account.id.clone(),
            enabled: false,
        })
        .await
        .expect("disable account");
    let disabled = bridge
        .service
        .web_companion_sync_config()
        .await
        .expect("config with disabled account");
    assert_eq!(disabled.enabled_sites, vec![TEST_SITE_ID.to_string()]);
    assert!(disabled.cursors.is_empty());
    assert_eq!(disabled.disabled_accounts.len(), 1);
    assert_eq!(disabled.disabled_accounts[0].site_id, TEST_SITE_ID);
    assert_eq!(
        disabled.disabled_accounts[0].account_identifier,
        "alice@example.com"
    );
}

#[tokio::test]
async fn immediate_poll_returns_task_and_settlement_roundtrips() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    create_companion_account(&bridge, "bob@example.com").await;

    let receiver = bridge
        .service
        .web_bridge
        .state()
        .enqueue_task(task("companion-t1"));
    let response = bridge
        .service
        .poll_web_companion(&poll_request("immediate", &[TEST_SITE_ID]))
        .await
        .expect("immediate poll")
        .expect("immediate poll always responds");
    assert_eq!(
        response.task.expect("task dispatched").task_id,
        "companion-t1"
    );
    assert_eq!(
        response.sync_config.enabled_sites,
        vec![TEST_SITE_ID.to_string()]
    );
    assert_eq!(response.sync_config.cursors.len(), 1);

    let bogus = bridge
        .service
        .settle_web_companion_task(
            "companion-t1",
            TaskResultRequest {
                status: "bogus".to_string(),
                site_reports: Vec::new(),
            },
        )
        .expect_err("unknown settlement status must be rejected");
    assert!(matches!(bogus, AppError::Validation(_)));

    let settled = bridge
        .service
        .settle_web_companion_task(
            "companion-t1",
            TaskResultRequest {
                status: "succeeded".to_string(),
                site_reports: Vec::new(),
            },
        )
        .expect("settle task");
    assert!(settled.settled);
    let settlement = receiver.await.expect("settlement received");
    assert_eq!(settlement.status, CompanionTaskSettlementStatus::Succeeded);

    let duplicate = bridge
        .service
        .settle_web_companion_task(
            "companion-t1",
            TaskResultRequest {
                status: "failed".to_string(),
                site_reports: Vec::new(),
            },
        )
        .expect("duplicate settlement is a no-op");
    assert!(!duplicate.settled);

    let empty_id = bridge
        .service
        .settle_web_companion_task(
            "   ",
            TaskResultRequest {
                status: "succeeded".to_string(),
                site_reports: Vec::new(),
            },
        )
        .expect_err("empty task id must be rejected");
    assert!(matches!(empty_id, AppError::Validation(_)));
}

#[tokio::test]
async fn immediate_poll_without_pending_task_returns_an_empty_slot() {
    let bridge = open_test_bridge().await;
    let response = bridge
        .service
        .poll_web_companion(&poll_request("immediate", &[TEST_SITE_ID]))
        .await
        .expect("immediate poll")
        .expect("immediate poll always responds");
    assert!(response.task.is_none());
    assert!(response.sync_config.enabled_sites.is_empty());
}

#[tokio::test]
async fn wait_mode_wakes_promptly_when_a_task_is_enqueued() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    assert_eq!(POLL_WAIT_TIMEOUT, Duration::from_secs(25));

    let state = bridge.service.web_bridge.state();
    let enqueue = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let _receiver = state.enqueue_task(task("companion-wake"));
    });

    let response = tokio::time::timeout(
        Duration::from_secs(2),
        bridge
            .service
            .poll_web_companion(&poll_request("wait", &[TEST_SITE_ID])),
    )
    .await
    .expect("long poll must wake on enqueue instead of waiting for the 25s timeout")
    .expect("wait poll")
    .expect("task returned");
    assert_eq!(response.task.expect("task").task_id, "companion-wake");

    enqueue.await.expect("enqueue task joined");
}

#[tokio::test]
async fn inflight_and_cancelled_tasks_stay_out_of_dispatch() {
    let bridge = open_test_bridge().await;
    let state = bridge.service.web_bridge.state();

    let _receiver = state.enqueue_task(task("companion-inflight"));
    assert!(
        state
            .next_task(&["companion-inflight".to_string()])
            .is_none(),
        "inflight tasks must remain queued"
    );
    let dispatched = state.next_task(&[]).expect("task dispatched once");
    assert_eq!(dispatched.task_id, "companion-inflight");

    let _cancelled = state.enqueue_task(task("companion-cancelled"));
    state.cancel_task("companion-cancelled");
    assert!(state.next_task(&[]).is_none());
}

#[tokio::test]
async fn poll_discovery_is_idempotent_and_bumps_accounts_exactly_once() {
    let bridge = open_test_bridge().await;
    register_enabled_web_adapter(&bridge, TEST_SITE_ID).await;
    let baseline = bridge.accounts_revision().await;

    let mut request = poll_request("immediate", &[TEST_SITE_ID]);
    request.discovered_accounts = Some(vec![DiscoveredAccount {
        site_id: TEST_SITE_ID.to_string(),
        account_identifier: "frank@example.com".to_string(),
        display_name: Some("Frank".to_string()),
        avatar_url: None,
    }]);
    bridge
        .service
        .poll_web_companion(&request)
        .await
        .expect("poll with discovered account");
    assert_eq!(
        bridge.accounts_revision().await,
        baseline + 1,
        "discovered account creation must bump StateDomain::Accounts exactly once"
    );

    bridge
        .service
        .poll_web_companion(&request)
        .await
        .expect("second poll with same discovered account");
    assert_eq!(
        bridge.accounts_revision().await,
        baseline + 1,
        "rediscovering an unchanged account must not bump state_revisions"
    );

    let mut ignored = poll_request("immediate", &[TEST_SITE_ID]);
    ignored.discovered_accounts = Some(vec![DiscoveredAccount {
        site_id: "unknown-site".to_string(),
        account_identifier: "grace@example.com".to_string(),
        display_name: None,
        avatar_url: None,
    }]);
    bridge
        .service
        .poll_web_companion(&ignored)
        .await
        .expect("unknown discovered site is skipped");
    assert_eq!(bridge.accounts_revision().await, baseline + 1);
    let account_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts")
        .fetch_one(bridge.pool())
        .await
        .expect("count accounts");
    assert_eq!(account_count, 1);
}
