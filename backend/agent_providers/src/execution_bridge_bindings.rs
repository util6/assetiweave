//! Capability-aware binding candidates for the「AI 业务绑定」view (#407).
//!
//! Kept in a sibling child module of `execution_bridge` so it can read the bridge's private
//! `service` handle while leaving every existing hunk of `execution_bridge.rs` untouched.
//!
//! The projection is deliberately **capability-only**: it never branches on a driver kind or
//! a runtime name. A greyed-out candidate is greyed out because the contract fields say so.

use agent_contracts::{AgentBindingCandidate, ModelDescriptor, ProviderInstanceId};

use super::AssetCoreExecutionBridge;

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
            .collect::<std::collections::HashMap<ProviderInstanceId, _>>();
        let instances = self.service.list_instances().await.unwrap_or_default();
        let default_models = instances
            .into_iter()
            .map(|record| {
                (
                    record.config.instance_id.clone(),
                    record.config.default_model.clone(),
                )
            })
            .collect::<std::collections::HashMap<_, _>>();

        snapshots
            .into_iter()
            .map(|snapshot| {
                let prefs = preferences.get(&snapshot.instance_id).cloned().unwrap_or_default();
                let models: Vec<ModelDescriptor> =
                    crate::model_preferences::apply_model_preferences(
                        snapshot.models.clone(),
                        &prefs,
                    );
                AgentBindingCandidate {
                    target_id: snapshot.instance_id.to_string(),
                    provider_instance_id: Some(snapshot.instance_id.clone()),
                    display_name: snapshot
                        .display_name
                        .clone()
                        .unwrap_or_else(|| snapshot.instance_id.to_string()),
                    enabled: snapshot.enabled,
                    available: snapshot.available && snapshot.enabled,
                    capabilities: snapshot.capabilities.clone(),
                    capability_probe_state: snapshot.capability_probe_state,
                    models,
                    default_model: default_models
                        .get(&snapshot.instance_id)
                        .cloned()
                        .flatten(),
                }
            })
            .collect()
    }
}
