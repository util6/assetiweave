//! Single source of truth for instance connectivity, persisted model verification records,
//! and probe/verification session receipts.
//!
//! All control-plane consumers (Account Center UI, AI business bindings, execution bridge cache,
//! dispatch gate, and `aiwc` CLI) derive readiness through [`ProviderStatusSnapshot::connectivity_status_at`]
//! instead of maintaining diverging `if/else` projections.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ids::{DriverKind, ProviderInstanceId},
    provider::{ProviderAuthStatus, ProviderHealthState, ProviderStatusSnapshot},
};

/// Canonical 5-state connectivity verdict derived purely from [`ProviderStatusSnapshot`].
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Deserialize,
    Eq,
    Hash,
    JsonSchema,
    Ord,
    PartialEq,
    PartialOrd,
    Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ConnectivityStatus {
    /// Enabled, available, `Ready`, probe-confirmed, authenticated (or unknown where driver
    /// does not assign auth), with no error and no active cooldown.
    Connected,
    /// Enabled and not known broken, but never actively confirmed or invalidated by a binary
    /// version or connection-config change.
    #[default]
    Unverified,
    /// Explicit authentication failure (`Unauthenticated` or `error_code == "auth_required"`).
    AuthRequired,
    /// Runtime error, unavailable, non-auth error code, or active rate-limit cooldown.
    Error,
    /// Disabled by the user.
    Disabled,
}

impl ConnectivityStatus {
    /// Stable machine-readable snake_case identifier.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Unverified => "unverified",
            Self::AuthRequired => "auth_required",
            Self::Error => "error",
            Self::Disabled => "disabled",
        }
    }

    /// True only when the instance may be admitted for business dispatch.
    pub const fn is_dispatch_ready(self) -> bool {
        matches!(self, Self::Connected)
    }
}

/// Persisted result of one manual isolated `OneShot` model verification.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ModelVerificationRecord {
    pub verified: bool,
    #[schemars(with = "String")]
    pub checked_at: DateTime<Utc>,
    pub elapsed_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_deleted: Option<bool>,
}

/// Structured receipt emitted whenever an active probe or model verification creates a native
/// agent session, so downstream birth-certificate tracking (B1) can prevent history pollution.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProbeSessionReceipt {
    pub driver: DriverKind,
    pub instance_id: ProviderInstanceId,
    pub native_session_id: String,
    /// Origin tag (`"active_probe"`, `"model_verification"`, or `"internal_execution"`).
    pub origin: String,
    /// Optional internal business purpose when `origin == "internal_execution"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_purpose: Option<String>,
    /// True iff the driver confirmed protocol-level deletion of this temporary session.
    pub session_deleted: bool,
    #[schemars(with = "String")]
    pub created_at: DateTime<Utc>,
}

/// Observer hook invoked by the control plane when a probe or verification creates a native session.
pub trait ProbeSessionSink: Send + Sync {
    fn on_probe_session(&self, receipt: ProbeSessionReceipt);
}

impl ProviderStatusSnapshot {
    /// True when a recorded cooldown timestamp is still in the future at `now`.
    pub fn is_cooldown_active_at(&self, now: DateTime<Utc>) -> bool {
        self.cooldown_until.is_some_and(|until| until > now)
    }

    /// Computes the canonical 5-state connectivity verdict at the current wall-clock time.
    pub fn connectivity_status(&self) -> ConnectivityStatus {
        self.connectivity_status_at(Utc::now())
    }

    /// Computes the canonical 5-state connectivity verdict at an explicit reference timestamp.
    pub fn connectivity_status_at(&self, now: DateTime<Utc>) -> ConnectivityStatus {
        if !self.enabled || self.state == ProviderHealthState::Disabled {
            return ConnectivityStatus::Disabled;
        }
        if self.auth_status == ProviderAuthStatus::Unauthenticated
            || self.error_code.as_deref() == Some("auth_required")
        {
            return ConnectivityStatus::AuthRequired;
        }
        if self.is_cooldown_active_at(now) {
            return ConnectivityStatus::Error;
        }
        if self.state == ProviderHealthState::Error || !self.available || self.error_code.is_some()
        {
            return ConnectivityStatus::Error;
        }
        if self.state == ProviderHealthState::Ready
            && self.available
            && self.capabilities.probe_state.is_confirmed()
        {
            return ConnectivityStatus::Connected;
        }
        ConnectivityStatus::Unverified
    }

    /// True only when [`Self::connectivity_status`] resolves to [`ConnectivityStatus::Connected`].
    pub fn is_dispatch_ready(&self) -> bool {
        self.connectivity_status() == ConnectivityStatus::Connected
    }
}

#[cfg(test)]
#[path = "connectivity_tests.rs"]
mod tests;
