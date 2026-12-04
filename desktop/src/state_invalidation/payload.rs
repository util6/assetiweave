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

/// Domain tokens owned by the configuration channel.
///
/// `plugins.json` is a file, not a table, so it has no `state_revisions` row: the
/// file watcher is the authority for it. A plugin enable/disable changes both
/// what the plugin layer sees (`plugins`) and the adapter list the UI renders
/// (`adapters`), so both tokens always travel together. `adapters` deliberately
/// reuses the `state_revisions` identifier of [`StateDomain::Adapters`] so a
/// frontend consumer sees one vocabulary across both channels.
pub(crate) const PLUGIN_CONFIG_DOMAINS: [&str; 2] = ["plugins", "adapters"];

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

    /// Payload for a detected `plugins.json` content change.
    pub(crate) fn for_plugin_config(tenant_id: impl Into<String>) -> Self {
        Self {
            tenant_id: tenant_id.into(),
            domains: PLUGIN_CONFIG_DOMAINS
                .iter()
                .map(|token| (*token).to_string())
                .collect(),
        }
    }
}

#[cfg(test)]
#[path = "payload_tests.rs"]
mod tests;
