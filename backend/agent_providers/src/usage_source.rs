//! Standardized per-account quota snapshots (`UsageSource`) and per-engine pooling.
//!
//! A [`UsageSource`] is the shape the accounts workspace renders: subscription windows, prepaid
//! balances, the plan label, the quota mode and the refresh policy. It is built from whatever a
//! driver could honestly report — a plain API key with no windows is a normal
//! [`QuotaMode::PayAsYouGoNoQuota`] account, never an error.

use agent_contracts::{
    classify_quota_mode, refresh_policy_for, DriverKind, ProviderInstanceId, QuotaMode,
    RefreshPolicy, UsageBalance, UsageLimitWindow, UsageLimitsSnapshot, UsageWindowKind,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::quota::{ProviderUsagePool, UsageAccount, UsageAggregator};

/// Default cooldown before an `AutoWithCooldown` account may be silently refreshed again.
///
/// Ten minutes is long enough that opening the workspace repeatedly cannot turn into
/// upstream polling, and short enough that a long-lived session still sees fresh numbers.
pub const DEFAULT_USAGE_REFRESH_COOLDOWN_MINS: i64 = 10;

/// What one guarded refresh attempt did.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum UsageRefreshOutcome {
    /// A single read was performed and the snapshot was persisted.
    Refreshed(UsageSource),
    /// The account is bound to [`RefreshPolicy::ManualOnly`]: zero upstream calls were made.
    SkippedManualOnly,
    /// The cache is younger than the cooldown: zero upstream calls were made.
    SkippedCooldown,
}

/// Result of one batch automatic refresh.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UsageRefreshReport {
    pub refreshed: Vec<String>,
    pub skipped_manual_only: Vec<String>,
    pub skipped_cooldown: Vec<String>,
    pub failed: Vec<String>,
}

/// One subscription quota window, with the remaining percentage made explicit.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UsageWindow {
    pub id: String,
    pub kind: UsageWindowKind,
    pub label: String,
    pub used_percent: f64,
    pub remaining_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_duration_mins: Option<u32>,
}

impl UsageWindow {
    fn from_limit(window: &UsageLimitWindow) -> Self {
        Self {
            id: window.id.clone(),
            kind: window.kind,
            label: window.label.clone(),
            used_percent: window.used_percent,
            remaining_percent: window.remaining_percent(),
            resets_at: window.resets_at,
            window_duration_mins: window.window_duration_mins,
        }
    }
}

/// The standardized quota snapshot of one account instance.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UsageSource {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Plan badge such as `Max` or `ChatGPT Pro 100 Subscription`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_label: Option<String>,
    pub quota_mode: QuotaMode,
    pub refresh_policy: RefreshPolicy,
    #[serde(default)]
    pub windows: Vec<UsageWindow>,
    #[serde(default)]
    pub balances: Vec<UsageBalance>,
    /// When the snapshot was last read from its source; `None` means "never fetched".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<DateTime<Utc>>,
    /// Honest explanation when the driver could not answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_message: Option<String>,
}

impl UsageSource {
    /// Builds a snapshot for an instance from what its driver reported.
    ///
    /// `snapshot` is `None` when the driver has no quota seam at all, which is exactly the
    /// pure API-key case.
    pub fn from_reported(
        instance_id: ProviderInstanceId,
        driver: DriverKind,
        display_name: Option<String>,
        plan_label: Option<String>,
        snapshot: Option<&UsageLimitsSnapshot>,
        balances: Vec<UsageBalance>,
        checked_at: Option<DateTime<Utc>>,
    ) -> Self {
        let windows = snapshot
            .map(|snapshot| {
                snapshot
                    .windows
                    .iter()
                    .map(UsageWindow::from_limit)
                    .collect()
            })
            .unwrap_or_default();
        Self {
            instance_id,
            refresh_policy: refresh_policy_for(&driver),
            quota_mode: classify_quota_mode(snapshot, &balances),
            driver,
            display_name,
            plan_label,
            windows,
            balances,
            checked_at: checked_at.or_else(|| snapshot.map(|snapshot| snapshot.checked_at)),
            unavailable_message: snapshot.and_then(|snapshot| snapshot.unavailable_message.clone()),
        }
    }

    /// True when this account may never be refreshed by an automatic flow.
    pub fn is_manual_only(&self) -> bool {
        self.refresh_policy == RefreshPolicy::ManualOnly
    }

    /// True when the cached snapshot is still inside `cooldown`.
    pub fn is_fresh(&self, now: DateTime<Utc>, cooldown: Duration) -> bool {
        self.checked_at
            .is_some_and(|checked_at| now - checked_at < cooldown)
    }

    /// The window with the least remaining quota, which is what a compact indicator shows.
    pub fn tightest_window(&self) -> Option<&UsageWindow> {
        self.windows.iter().min_by(|left, right| {
            left.remaining_percent
                .partial_cmp(&right.remaining_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    }

    /// Rebuilds the driver-shaped limits snapshot from the standardized windows.
    ///
    /// `None` for an account that reports no windows at all, which is the honest answer for
    /// a prepaid or pay-as-you-go account rather than an empty snapshot pretending to be data.
    pub fn as_limits_snapshot(&self) -> Option<UsageLimitsSnapshot> {
        if self.windows.is_empty() {
            return None;
        }
        Some(UsageLimitsSnapshot {
            checked_at: self.checked_at.unwrap_or_else(Utc::now),
            windows: self
                .windows
                .iter()
                .map(|window| UsageLimitWindow {
                    id: window.id.clone(),
                    kind: window.kind,
                    label: window.label.clone(),
                    model_ids: Vec::new(),
                    used_percent: window.used_percent,
                    resets_at: window.resets_at,
                    window_duration_mins: window.window_duration_mins,
                })
                .collect(),
            zero_spend_cap: None,
            unavailable_reason: None,
            unavailable_message: None,
            plan_label: self.plan_label.clone(),
        })
    }

    fn as_account(&self) -> Option<UsageAccount> {
        Some(UsageAccount {
            instance_id: self.instance_id.clone(),
            display_name: self.display_name.clone(),
            driver: self.driver.clone(),
            plan: self.plan_label.clone(),
            limits: self.as_limits_snapshot()?,
        })
    }
}

/// Pools the remaining quota of every account **of the same engine**.
///
/// Pooling never crosses engines: a Codex window and a Claude window are different
/// subscriptions even when both are labelled "weekly".
pub fn engine_usage_pools(sources: &[UsageSource], now: DateTime<Utc>) -> Vec<ProviderUsagePool> {
    let mut drivers: Vec<DriverKind> = Vec::new();
    for source in sources {
        if !drivers.contains(&source.driver) {
            drivers.push(source.driver.clone());
        }
    }
    drivers.sort();
    let aggregator = UsageAggregator;
    let mut pools = Vec::new();
    for driver in drivers {
        let accounts: Vec<UsageAccount> = sources
            .iter()
            .filter(|source| source.driver == driver)
            .filter_map(UsageSource::as_account)
            .collect();
        if accounts.is_empty() {
            continue;
        }
        pools.extend(aggregator.aggregate(accounts, now).pools);
    }
    pools
}

#[cfg(test)]
#[path = "usage_source_tests.rs"]
mod tests;
