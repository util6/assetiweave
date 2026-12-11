//! Standardized quota / balance contracts and the refresh-policy guard.
//!
//! The guard lives in the bottom-most contract crate on purpose: both the control plane
//! (`agent_providers`) and the engine drivers (`agent_engine`) depend on this crate, so an
//! automatic refresh can be refused *at the adapter seam* and not merely by the caller that
//! happens to remember to check. A driver whose policy is [`RefreshPolicy::ManualOnly`] can
//! therefore never be reached by an automatic flow, no matter which host path assembles it.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{
    ids::DriverKind,
    provider::{UsageLimitsSnapshot, UsageUnavailableReason},
};

/// How an account's quota is shaped, independent of which vendor reported it.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaMode {
    /// Time windows such as a 5-hour short window and a 7-day cycle.
    SubscriptionWindows,
    /// Prepaid / gateway credit with a currency balance.
    PrepaidBalance,
    /// A plain API key with no fixed window quota. Never an error state.
    PayAsYouGoNoQuota,
    /// The driver honestly reports that it cannot answer.
    Unsupported,
}

/// Whether an account's quota may be refreshed without an explicit user click.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshPolicy {
    /// May be refreshed silently once the cache is older than the cooldown.
    AutoWithCooldown,
    /// May only be refreshed by an explicit per-account user action.
    ManualOnly,
}

/// What asked for a quota read.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageRefreshTrigger {
    /// Page entry, cooldown expiry, or any batch/global refresh.
    Auto,
    /// An explicit per-account 「刷新配额」 click.
    Manual,
}

impl UsageRefreshTrigger {
    /// Returns whether this trigger may read quota for `driver`.
    ///
    /// [`UsageRefreshTrigger::Auto`] is refused for every [`RefreshPolicy::ManualOnly`]
    /// driver. This is the single decision point of the anti-risk guard.
    pub fn allows(self, driver: &DriverKind) -> bool {
        match self {
            Self::Manual => true,
            Self::Auto => refresh_policy_for(driver) != RefreshPolicy::ManualOnly,
        }
    }
}

/// The refresh policy bound to a driver family.
///
/// Antigravity's quota query hits the upstream platform on every call, so it is
/// permanently locked to [`RefreshPolicy::ManualOnly`]. The binding is not configurable:
/// no instance config, gateway template or custom slug can opt out of it.
pub fn refresh_policy_for(driver: &DriverKind) -> RefreshPolicy {
    match driver {
        DriverKind::Antigravity => RefreshPolicy::ManualOnly,
        _ => RefreshPolicy::AutoWithCooldown,
    }
}

/// One prepaid / gateway balance item.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UsageBalance {
    /// ISO-4217 currency code or a credit unit such as `credits`.
    pub currency: String,
    /// Remaining amount in `currency`.
    pub remaining: f64,
    /// Total granted amount when the source reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<f64>,
    /// When the balance expires, when the source reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<DateTime<Utc>>,
}

/// Classifies an account's quota shape from whatever the driver could report.
///
/// An account with no windows and no balances is [`QuotaMode::PayAsYouGoNoQuota`] — a
/// plain API key is a normal, healthy state, never an error.
pub fn classify_quota_mode(
    snapshot: Option<&UsageLimitsSnapshot>,
    balances: &[UsageBalance],
) -> QuotaMode {
    if snapshot.is_some_and(|snapshot| !snapshot.windows.is_empty()) {
        return QuotaMode::SubscriptionWindows;
    }
    if !balances.is_empty() {
        return QuotaMode::PrepaidBalance;
    }
    if snapshot.is_some_and(|snapshot| {
        snapshot.unavailable_reason == Some(UsageUnavailableReason::Unsupported)
    }) {
        return QuotaMode::Unsupported;
    }
    QuotaMode::PayAsYouGoNoQuota
}

#[cfg(test)]
#[path = "quota_tests.rs"]
mod tests;
