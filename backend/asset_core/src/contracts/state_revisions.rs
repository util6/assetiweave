//! Global domain revision identity (#345 / T13, #438 / T05).
//!
//! Cross-process "did state change?" checks read a single fixed-size table
//! (`state_revisions`, one row per domain). The domain set is a
//! compile-time enum so no write path can drift into a bare string typo, and
//! the six identifiers are the only legal persisted values.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The bounded set of synchronized state domains.
///
/// Every domain maps to exactly one persisted identifier ([`StateDomain::as_str`])
/// and one row in `state_revisions`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StateDomain {
    /// Conversation import, sync, cleanup and deletion.
    Conversations,
    /// Conversation adapter registration, enable/disable, install/uninstall.
    Adapters,
    /// Account creation, status changes, login/logout.
    Accounts,
    /// Skill source scanning, group management, target and mount intent changes.
    Skills,
    /// Application settings saves.
    Settings,
    /// AI orchestration runs, tasks, gates, and automations (ADR-0031).
    Orchestration,
}

impl StateDomain {
    /// Every domain, in a stable order (persisted read order and JSON order).
    pub const ALL: [StateDomain; 6] = [
        StateDomain::Conversations,
        StateDomain::Adapters,
        StateDomain::Accounts,
        StateDomain::Skills,
        StateDomain::Settings,
        StateDomain::Orchestration,
    ];

    /// Number of domains; `state_revisions` never holds more rows than this.
    pub const COUNT: usize = Self::ALL.len();

    /// The persisted identifier. This is the single source of truth for the
    /// strings that land in `state_revisions.domain`.
    pub const fn as_str(self) -> &'static str {
        match self {
            StateDomain::Conversations => "conversations",
            StateDomain::Adapters => "adapters",
            StateDomain::Accounts => "accounts",
            StateDomain::Skills => "skills",
            StateDomain::Settings => "settings",
            StateDomain::Orchestration => "orchestration",
        }
    }

    /// Parse a persisted identifier. Unknown values are rejected rather than
    /// silently coerced, so a stale row from a future schema can never be
    /// attributed to a different domain.
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|domain| domain.as_str() == value)
    }
}

impl std::fmt::Display for StateDomain {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A tenant's full revision vector.
///
/// Missing domains read as revision `0` and are never an error: a fresh tenant
/// legitimately has no row yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateRevisions {
    revisions: BTreeMap<StateDomain, i64>,
}

impl StateRevisions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an already-persisted revision. Values below zero are clamped to
    /// zero because the column is a monotonic counter.
    pub fn set(&mut self, domain: StateDomain, revision: i64) {
        self.revisions.insert(domain, revision.max(0));
    }

    /// Revision of one domain; `0` when the tenant has never written it.
    pub fn revision(&self, domain: StateDomain) -> i64 {
        self.revisions.get(&domain).copied().unwrap_or(0)
    }

    /// All six domains in [`StateDomain::ALL`] order, missing ones as `0`.
    pub fn entries(&self) -> impl Iterator<Item = (StateDomain, i64)> + '_ {
        StateDomain::ALL
            .into_iter()
            .map(|domain| (domain, self.revision(domain)))
    }
}

#[cfg(test)]
#[path = "state_revisions_tests.rs"]
mod tests;
