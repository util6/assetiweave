//! The `ManualOnly` guard, proved at the control-plane seam.
//!
//! `FakeAdapter::usage_reads()` counts calls to the adapter's quota seam, which is exactly
//! what an Antigravity upstream request is made from.

use std::sync::Arc;

use agent_contracts::{DriverKind, QuotaMode, UsageWindowKind};
use chrono::Duration;

use super::*;
use crate::test_support::{usage_snapshot, window, FakeAdapter, TestService};

fn subscription() -> UsageLimitsSnapshot {
    usage_snapshot(vec![window(
        "five_hour",
        UsageWindowKind::Session,
        25.0,
        Some(std::time::Duration::from_secs(3_600)),
    )])
}

#[tokio::test]
async fn batch_auto_refresh_makes_strictly_zero_antigravity_quota_calls() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Antigravity));
    adapter.set_usage(subscription());
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .create_instance("antigravity-work", DriverKind::Antigravity)
        .await;

    let report = ts
        .service
        .refresh_usage_sources_auto(None)
        .await
        .expect("batch auto refresh");

    assert_eq!(
        adapter.usage_reads(),
        0,
        "the batch automatic path must never touch a ManualOnly account"
    );
    assert_eq!(
        report.skipped_manual_only,
        vec![record.config.instance_id.to_string()]
    );
    assert!(report.refreshed.is_empty());
}

#[tokio::test]
async fn page_entry_auto_refresh_of_one_account_is_refused_for_manual_only() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Antigravity));
    adapter.set_usage(subscription());
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .create_instance("antigravity-work", DriverKind::Antigravity)
        .await;

    let outcome = ts
        .service
        .refresh_usage_source(&record.config.instance_id, UsageRefreshTrigger::Auto)
        .await
        .expect("auto refresh");

    assert_eq!(outcome, UsageRefreshOutcome::SkippedManualOnly);
    assert_eq!(adapter.usage_reads(), 0);
    assert!(
        ts.service
            .repository
            .get_usage_source(&record.config.instance_id)
            .await
            .expect("read")
            .is_none(),
        "a refused automatic refresh must not even write a snapshot"
    );
}

#[tokio::test]
async fn explicit_manual_refresh_is_the_only_path_that_reads_antigravity_quota() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Antigravity));
    adapter.set_usage(subscription());
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .create_instance("antigravity-work", DriverKind::Antigravity)
        .await;

    let outcome = ts
        .service
        .refresh_usage_source(&record.config.instance_id, UsageRefreshTrigger::Manual)
        .await
        .expect("manual refresh");

    assert_eq!(adapter.usage_reads(), 1, "one click, one read");
    let UsageRefreshOutcome::Refreshed(source) = outcome else {
        panic!("manual refresh must produce a snapshot");
    };
    assert!(source.is_manual_only());
    assert_eq!(source.quota_mode, QuotaMode::SubscriptionWindows);
    assert_eq!(source.windows.len(), 1);

    // A batch auto refresh right after the manual click still performs zero reads.
    ts.service
        .refresh_usage_sources_auto(None)
        .await
        .expect("batch auto refresh");
    assert_eq!(adapter.usage_reads(), 1);
}

#[tokio::test]
async fn auto_refresh_honours_the_cooldown_for_auto_accounts() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_usage(subscription());
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    ts.create_instance("codex-work", DriverKind::Codex).await;

    let first = ts
        .service
        .refresh_usage_sources_auto(None)
        .await
        .expect("first batch");
    assert_eq!(first.refreshed.len(), 1);
    assert_eq!(adapter.usage_reads(), 1);

    let second = ts
        .service
        .refresh_usage_sources_auto(Some(Duration::minutes(10)))
        .await
        .expect("second batch");
    assert_eq!(second.refreshed.len(), 0);
    assert_eq!(second.skipped_cooldown.len(), 1);
    assert_eq!(adapter.usage_reads(), 1, "a fresh cache must not re-read");
}

#[tokio::test]
async fn an_account_without_windows_is_pay_as_you_go_not_an_error() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::OpenCode));
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    let record = ts
        .create_instance("opencode-key", DriverKind::OpenCode)
        .await;

    let outcome = ts
        .service
        .refresh_usage_source(&record.config.instance_id, UsageRefreshTrigger::Auto)
        .await
        .expect("auto refresh");

    let UsageRefreshOutcome::Refreshed(source) = outcome else {
        panic!("an API-key account refreshes normally");
    };
    assert_eq!(source.quota_mode, QuotaMode::PayAsYouGoNoQuota);
    assert!(source.windows.is_empty());
    assert!(!source.is_manual_only());
}

#[tokio::test]
async fn cached_usage_sources_never_call_any_adapter() {
    let adapter = Arc::new(FakeAdapter::new(DriverKind::Codex));
    adapter.set_usage(subscription());
    let ts = TestService::with_adapter(Some(Arc::clone(&adapter))).await;
    ts.create_instance("codex-work", DriverKind::Codex).await;
    ts.service
        .probe_passive(&ProviderInstanceId::parse("codex-work").expect("id"))
        .await
        .expect("probe");

    let sources = ts.service.usage_sources().await.expect("sources");

    assert_eq!(adapter.usage_reads(), 0, "reading the workspace is free");
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].quota_mode, QuotaMode::SubscriptionWindows);
}
