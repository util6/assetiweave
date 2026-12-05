//! Wire shape of the `state-invalidated` event (#350 / T20, Spec 02 #331).
//!
//! ADR-0017 draws a hard line between two broadcast tracks: `task-updated`
//! carries background-task progress, and `state-invalidated` carries *only*
//! cross-domain state invalidation. This module therefore owns the event name and
//! the payload, and nothing here mentions a task.
//!
//! Payload:
//!
//! ```json
//! { "tenantId": "default", "domains": ["conversations"] }
//! ```
//!
//! `domains` is an open list of domain tokens. Consumers must tolerate unknown
//! tokens (a newer host may learn a new domain) and must treat the whole list as
//! one batch: the host emits a single aggregated event per observation, never one
//! event per domain.

use crate::backend::domain::StateDomain;
use serde::Serialize;

/// The single cross-process invalidation event.
pub(crate) const STATE_INVALIDATED_EVENT: &str = "state-invalidated";

/// Aggregated invalidation notice for one tenant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StateInvalidatedPayload {
    /// Tenant the change belongs to. Consumers drop events for a tenant they are
    /// not showing instead of refetching another tenant's caches.
    pub(crate) tenant_id: String,
    /// Domain tokens that actually advanced, in stable order. Never empty.
    pub(crate) domains: Vec<String>,
}

impl StateInvalidatedPayload {
    /// Build a payload from revision domains, preserving [`StateDomain::ALL`]
    /// order. Returns `None` for an empty list so callers can never emit an
    /// event that says "nothing changed".
    pub(crate) fn from_state_domains(
        tenant_id: impl Into<String>,
        domains: &[StateDomain],
    ) -> Option<Self> {
        if domains.is_empty() {
            return None;
        }
        let mut tokens: Vec<String> = domains
            .iter()
            .map(|domain| domain.as_str().to_string())
            .collect();
        tokens.dedup();
        Some(Self {
            tenant_id: tenant_id.into(),
            domains: tokens,
        })
    }

    /// Build a payload from arbitrary open domain tokens (for example `providers`).
    ///
    /// This deliberately bypasses [`StateDomain`]: control-plane domains are not
    /// rows in the app.db `state_revisions` table, so they must never be added to
    /// the [`StateDomain`] enum (which would pollute the six-domain revision
    /// diffing). Trimmed empty tokens are dropped; order is preserved.
    pub(crate) fn from_domain_tokens(
        tenant_id: impl Into<String>,
        tokens: &[&str],
    ) -> Option<Self> {
        let mut domains: Vec<String> = tokens
            .iter()
            .map(|token| token.trim())
            .filter(|token| !token.is_empty())
            .map(str::to_string)
            .collect();
        if domains.is_empty() {
            return None;
        }
        domains.dedup();
        Some(Self {
            tenant_id: tenant_id.into(),
            domains,
        })
    }
}

#[cfg(test)]
#[path = "payload_tests.rs"]
mod tests;
