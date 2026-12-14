//! Capability-aware binding candidates for the「AI 业务绑定」view (#407, extended by #428).
//!
//! Kept in a sibling child module of `execution_bridge` so it can read the bridge's private
//! `service` handle while leaving every existing hunk of `execution_bridge.rs` untouched.
//!
//! The projection is deliberately **capability-only**: it never branches on a driver kind or
//! a runtime name. A filtered-out candidate is filtered out because the contract fields say so.
//!
//! #428 adds the account metadata a net-list picker needs (engine brand, account identifier,
//! storage layout, free-text plan tag, default-account mark, compact quota digest and the
//! connectivity verdict) without changing the admission rule, which still lives in
//! `asset_core`.

use std::collections::HashMap;

use agent_contracts::{
    AgentBindingCandidate, AgentBindingQuotaSummary, ModelDescriptor, ProviderAuthStatus,
    ProviderInstanceId, StorageLayout,
};

use crate::usage_source::UsageSource;

use super::AssetCoreExecutionBridge;

/// Clamps a `0.0..=100.0` percentage into the compact whole-number digest the read model carries.
fn whole_percent(raw: f64) -> u8 {
    if !raw.is_finite() {
        return 0;
    }
    raw.round().clamp(0.0, 100.0) as u8
}

/// Picks the single tightest cached window of one account.
///
/// Returns `None` when the account reported no window at all — a plain API-key account is a
/// normal state, never an error.
fn tightest_window(source: &UsageSource) -> Option<AgentBindingQuotaSummary> {
    source
        .windows
        .iter()
        .min_by(|left, right| {
            left.remaining_percent
                .partial_cmp(&right.remaining_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|window| AgentBindingQuotaSummary {
            label: window.label.clone(),
            kind: window.kind,
            used_percent: whole_percent(window.used_percent),
            remaining_percent: whole_percent(window.remaining_percent),
        })
}

/// Everything the candidate projection needs from one persisted instance row.
struct InstanceFacts {
    default_model: Option<String>,
    account_identifier: Option<String>,
    storage_layout: StorageLayout,
    plan_label: Option<String>,
}

impl AssetCoreExecutionBridge {
    /// Builds one candidate per control-plane instance, with the instance's model
    /// favourite-pinning and hidden filtering already applied.
    pub(crate) async fn binding_candidates(&self) -> Vec<AgentBindingCandidate> {
        let snapshots = match self.service.list_status_snapshots().await {
            Ok(snapshots) => snapshots,
            Err(error) => {
                tracing::warn!(
                    action = "providers.binding_candidates",
                    error = %error,
                    "failed to list provider status snapshots for AI business bindings"
                );
                return Vec::new();
            }
        };
        let preferences = self
            .service
            .repository()
            .list_model_preferences()
            .await
            .unwrap_or_default()
            .into_iter()
            .collect::<HashMap<ProviderInstanceId, _>>();
        let facts: HashMap<ProviderInstanceId, InstanceFacts> = self
            .service
            .list_instances()
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|record| {
                (
                    record.config.instance_id.clone(),
                    InstanceFacts {
                        default_model: record.config.default_model.clone(),
                        account_identifier: record.config.account_identifier.clone(),
                        storage_layout: record.config.storage_layout,
                        plan_label: record.config.plan_label.clone(),
                    },
                )
            })
            .collect();
        let defaults = self
            .service
            .list_resolved_driver_defaults()
            .await
            .unwrap_or_default();
        // Pure cache read: opening the bindings view must never reach an upstream quota API.
        let quotas: HashMap<ProviderInstanceId, AgentBindingQuotaSummary> =
            match self.service.usage_sources().await {
                Ok(sources) => sources
                    .iter()
                    .filter_map(|source| {
                        tightest_window(source).map(|summary| (source.instance_id.clone(), summary))
                    })
                    .collect(),
                Err(error) => {
                    tracing::warn!(
                        action = "providers.binding_candidates",
                        error = %error,
                        "failed to read cached usage sources for AI business bindings"
                    );
                    HashMap::new()
                }
            };

        snapshots
            .into_iter()
            .map(|snapshot| {
                let prefs = preferences
                    .get(&snapshot.instance_id)
                    .cloned()
                    .unwrap_or_default();
                let models: Vec<ModelDescriptor> =
                    crate::model_preferences::apply_model_preferences(
                        snapshot.models.clone(),
                        &prefs,
                    );
                let facts = facts.get(&snapshot.instance_id);
                AgentBindingCandidate {
                    target_id: snapshot.instance_id.to_string(),
                    provider_instance_id: Some(snapshot.instance_id.clone()),
                    display_name: snapshot
                        .display_name
                        .clone()
                        .unwrap_or_else(|| snapshot.instance_id.to_string()),
                    driver: snapshot.driver.clone(),
                    account_identifier: snapshot
                        .account_identifier
                        .clone()
                        .or_else(|| facts.and_then(|facts| facts.account_identifier.clone())),
                    storage_layout: facts.map(|facts| facts.storage_layout).unwrap_or_default(),
                    plan_label: facts.and_then(|facts| facts.plan_label.clone()),
                    is_default_for_driver: defaults.get(&snapshot.driver)
                        == Some(&snapshot.instance_id),
                    quota_summary: quotas.get(&snapshot.instance_id).cloned(),
                    enabled: snapshot.enabled,
                    available: snapshot.available && snapshot.enabled,
                    // Deliberately **not** `== Authenticated`, and deliberately different from
                    // `execution_bridge.rs`. Only `claude` / `codex` / `antigravity` ever assign
                    // an auth status; `generic_acp`, `opencode` and `codebuddy` have no such
                    // assignment anywhere in this workspace, so their snapshot keeps the
                    // control plane's `Unknown` default. A strict comparison would therefore
                    // exclude OpenCode, CodeBuddy and every custom ACP runtime from the
                    // binding candidates **permanently**, which no amount of probing could
                    // ever repair. "Probe-confirmed" is not this field's job: it is carried by
                    // `admission.allowed` in `asset_core`, and an instance that was never
                    // observed never reaches the net list in the first place. What this field
                    // must express is the one thing a snapshot can actually prove — the
                    // account explicitly reported itself signed out.
                    connected: snapshot.auth_status != ProviderAuthStatus::Unauthenticated,
                    capabilities: snapshot.capabilities.clone(),
                    models,
                    default_model: facts.and_then(|facts| facts.default_model.clone()),
                }
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "execution_bridge_bindings_tests.rs"]
mod tests;
