use agent_contracts::UsageWindowKind;
use chrono::{TimeZone as _, Utc};

use super::*;
use crate::test_support::{usage_snapshot, window};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 12, 9, 0, 0)
        .single()
        .expect("time")
}

fn source(id: &str, driver: DriverKind, snapshot: Option<&UsageLimitsSnapshot>) -> UsageSource {
    UsageSource::from_reported(
        ProviderInstanceId::parse(id).expect("id"),
        driver,
        Some(id.to_string()),
        None,
        snapshot,
        Vec::new(),
        None,
    )
}

#[test]
fn antigravity_sources_are_manual_only_and_others_are_not() {
    let antigravity = source("agy", DriverKind::Antigravity, None);
    let codex = source("codex", DriverKind::Codex, None);
    assert!(antigravity.is_manual_only());
    assert!(!codex.is_manual_only());
}

#[test]
fn windows_expose_remaining_percent_and_reset_time() {
    let snapshot = usage_snapshot(vec![window(
        "five_hour",
        UsageWindowKind::Session,
        80.0,
        Some(std::time::Duration::from_secs(1_800)),
    )]);
    let built = source("claude", DriverKind::Claude, Some(&snapshot));
    assert_eq!(built.quota_mode, QuotaMode::SubscriptionWindows);
    assert_eq!(built.windows.len(), 1);
    assert!((built.windows[0].remaining_percent - 20.0).abs() < f64::EPSILON);
    assert!(built.windows[0].resets_at.is_some());
    assert_eq!(
        built.tightest_window().map(|window| window.id.as_str()),
        Some("five_hour")
    );
}

#[test]
fn pure_api_key_account_is_pay_as_you_go_not_an_error() {
    let built = source("opencode", DriverKind::OpenCode, None);
    assert_eq!(built.quota_mode, QuotaMode::PayAsYouGoNoQuota);
    assert!(built.windows.is_empty());
    assert!(built.balances.is_empty());
    assert!(built.unavailable_message.is_none());
    assert!(built.tightest_window().is_none());
}

#[test]
fn unsupported_driver_answer_is_reported_honestly() {
    let snapshot = UsageLimitsSnapshot {
        checked_at: now(),
        windows: Vec::new(),
        zero_spend_cap: None,
        unavailable_reason: Some(agent_contracts::UsageUnavailableReason::Unsupported),
        unavailable_message: Some("no quota seam".to_string()),
        plan_label: None,
    };
    let built = source("generic", DriverKind::GenericAcp, Some(&snapshot));
    assert_eq!(built.quota_mode, QuotaMode::Unsupported);
    assert_eq!(built.unavailable_message.as_deref(), Some("no quota seam"));
}

#[test]
fn gateway_balance_without_windows_is_prepaid() {
    let built = UsageSource::from_reported(
        ProviderInstanceId::parse("gateway").expect("id"),
        DriverKind::Custom("openrouter".to_string()),
        Some("OpenRouter".to_string()),
        Some("Pay-as-you-go credits".to_string()),
        None,
        vec![UsageBalance {
            currency: "USD".to_string(),
            remaining: 7.5,
            total: Some(10.0),
            expires_at: None,
        }],
        Some(now()),
    );
    assert_eq!(built.quota_mode, QuotaMode::PrepaidBalance);
    assert_eq!(built.balances.len(), 1);
    assert_eq!(built.plan_label.as_deref(), Some("Pay-as-you-go credits"));
}

#[test]
fn pools_never_mix_two_engines() {
    let codex = source(
        "codex-a",
        DriverKind::Codex,
        Some(&usage_snapshot(vec![window(
            "secondary",
            UsageWindowKind::Weekly,
            20.0,
            None,
        )])),
    );
    let claude = source(
        "claude-a",
        DriverKind::Claude,
        Some(&usage_snapshot(vec![window(
            "five_hour",
            UsageWindowKind::Session,
            60.0,
            None,
        )])),
    );
    let pools = engine_usage_pools(&[codex, claude], now());
    assert_eq!(pools.len(), 2, "one pool per engine, never merged");
    for pool in &pools {
        assert_eq!(pool.members.len(), 1);
    }
}

#[test]
fn same_engine_accounts_pool_into_one_window() {
    let first = source(
        "codex-a",
        DriverKind::Codex,
        Some(&usage_snapshot(vec![window(
            "secondary",
            UsageWindowKind::Weekly,
            20.0,
            None,
        )])),
    );
    let second = source(
        "codex-b",
        DriverKind::Codex,
        Some(&usage_snapshot(vec![window(
            "secondary",
            UsageWindowKind::Weekly,
            40.0,
            None,
        )])),
    );
    let pools = engine_usage_pools(&[first, second], now());
    assert_eq!(pools.len(), 1);
    assert_eq!(pools[0].members.len(), 2);
    assert_eq!(pools[0].used_percent, 30);
    assert_eq!(pools[0].remaining_percent, 70);
}

#[test]
fn source_roundtrips_through_json() {
    let built = source(
        "codex-a",
        DriverKind::Codex,
        Some(&usage_snapshot(vec![window(
            "secondary",
            UsageWindowKind::Weekly,
            20.0,
            None,
        )])),
    );
    let raw = serde_json::to_string(&built).expect("serialize");
    let restored: UsageSource = serde_json::from_str(&raw).expect("deserialize");
    assert_eq!(restored, built);
}
