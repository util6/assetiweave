use chrono::{TimeZone as _, Utc};

use super::*;
use crate::provider::{UsageLimitWindow, UsageWindowKind};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 12, 9, 0, 0)
        .single()
        .expect("time")
}

#[test]
fn antigravity_is_permanently_bound_to_manual_only() {
    assert_eq!(
        refresh_policy_for(&DriverKind::Antigravity),
        RefreshPolicy::ManualOnly
    );
    // The binding is driver-level, not config-level: a custom slug that merely
    // spells the same driver must not be able to opt out of it.
    assert_eq!(
        refresh_policy_for(&DriverKind::parse("antigravity").expect("driver")),
        RefreshPolicy::ManualOnly
    );
}

#[test]
fn every_other_driver_stays_on_auto_with_cooldown() {
    for driver in [
        DriverKind::Codex,
        DriverKind::Claude,
        DriverKind::CodeBuddy,
        DriverKind::OpenCode,
        DriverKind::GenericAcp,
        DriverKind::Custom("acme".to_string()),
    ] {
        assert_eq!(
            refresh_policy_for(&driver),
            RefreshPolicy::AutoWithCooldown,
            "driver {driver:?} must stay auto-refreshable"
        );
    }
}

#[test]
fn automatic_trigger_is_refused_for_manual_only_drivers_only() {
    assert!(!UsageRefreshTrigger::Auto.allows(&DriverKind::Antigravity));
    assert!(UsageRefreshTrigger::Manual.allows(&DriverKind::Antigravity));
    assert!(UsageRefreshTrigger::Auto.allows(&DriverKind::Codex));
}

#[test]
fn windows_classify_as_subscription_quota() {
    let snapshot = UsageLimitsSnapshot {
        checked_at: now(),
        windows: vec![UsageLimitWindow {
            id: "five_hour".to_string(),
            kind: UsageWindowKind::Session,
            label: "5-hour".to_string(),
            model_ids: Vec::new(),
            used_percent: 40.0,
            resets_at: Some(now()),
            window_duration_mins: Some(300),
        }],
        zero_spend_cap: None,
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: None,
    };
    assert_eq!(
        classify_quota_mode(Some(&snapshot), &[]),
        QuotaMode::SubscriptionWindows
    );
}

#[test]
fn balances_without_windows_classify_as_prepaid() {
    let balance = UsageBalance {
        currency: "USD".to_string(),
        remaining: 12.5,
        total: Some(20.0),
        expires_at: None,
    };
    assert_eq!(
        classify_quota_mode(None, std::slice::from_ref(&balance)),
        QuotaMode::PrepaidBalance
    );
}

#[test]
fn unsupported_snapshot_never_pretends_to_be_pay_as_you_go() {
    let snapshot = UsageLimitsSnapshot {
        checked_at: now(),
        windows: Vec::new(),
        zero_spend_cap: None,
        unavailable_reason: Some(UsageUnavailableReason::Unsupported),
        unavailable_message: None,
        plan_label: None,
    };
    assert_eq!(
        classify_quota_mode(Some(&snapshot), &[]),
        QuotaMode::Unsupported
    );
}

#[test]
fn empty_snapshot_is_pay_as_you_go_not_an_error() {
    let snapshot = UsageLimitsSnapshot {
        checked_at: now(),
        windows: Vec::new(),
        zero_spend_cap: None,
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: None,
    };
    assert_eq!(
        classify_quota_mode(Some(&snapshot), &[]),
        QuotaMode::PayAsYouGoNoQuota
    );
    assert_eq!(classify_quota_mode(None, &[]), QuotaMode::PayAsYouGoNoQuota);
}

#[test]
fn quota_mode_wire_values_are_stable() {
    assert_eq!(
        serde_json::to_string(&QuotaMode::SubscriptionWindows).expect("json"),
        "\"subscription_windows\""
    );
    assert_eq!(
        serde_json::to_string(&QuotaMode::PayAsYouGoNoQuota).expect("json"),
        "\"pay_as_you_go_no_quota\""
    );
    assert_eq!(
        serde_json::to_string(&RefreshPolicy::ManualOnly).expect("json"),
        "\"manual_only\""
    );
}
