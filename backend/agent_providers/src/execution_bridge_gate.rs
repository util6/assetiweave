//! Capability admission gate for [`crate::execution_bridge`].
//!
//! Every business execution is admitted **before** any child process is spawned. The verdict
//! reads [`ProviderCapabilities`] plus [`CapabilityProbeState`] through the declarative
//! [`agent_contracts::workload`] API only: there is deliberately no branch on
//! [`agent_contracts::DriverKind`] or on any runtime name in this file, so a driver earns
//! admission by advertising capabilities, never by being the driver it is.
//!
//! Living in a sibling file keeps `execution_bridge.rs` under the backend file-size limit and
//! mirrors the existing `execution_bridge_turn.rs` / `execution_bridge_support.rs` split.

use agent_contracts::{
    workload::admission_for_purpose, AgentExecutionPortError, AgentExecutionPurpose,
    ConnectivityStatus, ProviderError,
};
use chrono::Utc;

use crate::{domain::ProviderInstanceRecord, execution_bridge_support::port_error};

use super::AssetCoreExecutionBridge;

impl AssetCoreExecutionBridge {
    /// Refuses the execution unless the resolved instance is dispatch-ready **and** satisfies
    /// this purpose's workload capabilities.
    ///
    /// Reads the hydrated status snapshot (which includes version-drift, config-fingerprint-drift,
    /// and expired-cooldown checks) with zero subprocesses. Control-plane pseudo-purposes stay
    /// ungated.
    pub(super) async fn admit_capabilities(
        &self,
        purpose: AgentExecutionPurpose,
        record: &ProviderInstanceRecord,
    ) -> Result<(), AgentExecutionPortError> {
        if purpose.workload_class().is_none() {
            return Ok(());
        }
        if !record.config.enabled {
            return Err(AgentExecutionPortError::AgentNotFound {
                target: record.config.instance_id.to_string(),
            });
        }
        // An instance with no persisted status row has never been observed: treat it as
        // unconfirmed capability state instead of synthesizing a runtime_unavailable error.
        if self
            .service
            .cached_status(&record.config.instance_id)
            .await
            .map_err(port_error)?
            .is_none()
        {
            return Err(AgentExecutionPortError::UnsupportedCapability {
                purpose: purpose.as_str().to_string(),
                missing: Vec::new(),
                unconfirmed: true,
            });
        }
        let snapshot = self
            .service
            .status_snapshot(&record.config.instance_id)
            .await
            .map_err(port_error)?;
        let now = Utc::now();
        let connectivity = snapshot.connectivity_status_at(now);

        match connectivity {
            ConnectivityStatus::Disabled => {
                return Err(AgentExecutionPortError::AgentNotFound {
                    target: record.config.instance_id.to_string(),
                });
            }
            ConnectivityStatus::AuthRequired => {
                return Err(AgentExecutionPortError::Provider(
                    ProviderError::AuthRequired {
                        message: snapshot.message.unwrap_or_else(|| {
                            "provider instance requires re-authentication".to_string()
                        }),
                        requires_sign_in: true,
                    },
                ));
            }
            ConnectivityStatus::Error if snapshot.is_cooldown_active_at(now) => {
                return Err(AgentExecutionPortError::Provider(
                    ProviderError::UsageLimit {
                        resets_at: snapshot.cooldown_until,
                        message: snapshot.message.unwrap_or_else(|| {
                            "provider instance is in rate-limit cooldown".to_string()
                        }),
                        code: snapshot.error_code.clone(),
                        verification_url: None,
                    },
                ));
            }
            ConnectivityStatus::Error => {
                return Err(AgentExecutionPortError::ExecutionFailed {
                    code: snapshot
                        .error_code
                        .unwrap_or_else(|| "provider_unavailable".to_string()),
                    message: snapshot
                        .message
                        .unwrap_or_else(|| "provider instance is unavailable".to_string()),
                    retryable: snapshot.retryable.unwrap_or(false),
                });
            }
            ConnectivityStatus::Connected | ConnectivityStatus::Unverified => {}
        }

        let admission = admission_for_purpose(purpose, &snapshot.capabilities);
        if !admission.allowed {
            // An unobserved snapshot has denied nothing: reporting its all-false contract fields
            // as「实测不支持」would invent verdicts. Only a confirmed snapshot may name missing items.
            let missing = if admission.unconfirmed {
                Vec::new()
            } else {
                admission
                    .missing_ids()
                    .into_iter()
                    .map(str::to_string)
                    .collect()
            };
            return Err(AgentExecutionPortError::UnsupportedCapability {
                purpose: purpose.as_str().to_string(),
                missing,
                unconfirmed: admission.unconfirmed,
            });
        }
        if connectivity == ConnectivityStatus::Unverified {
            return Err(AgentExecutionPortError::UnsupportedCapability {
                purpose: purpose.as_str().to_string(),
                missing: Vec::new(),
                unconfirmed: true,
            });
        }
        Ok(())
    }
}
