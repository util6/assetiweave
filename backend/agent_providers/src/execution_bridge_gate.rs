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
    CapabilityProbeState, ProviderCapabilities,
};

use crate::{domain::ProviderInstanceRecord, execution_bridge_support::port_error};

use super::AssetCoreExecutionBridge;

impl AssetCoreExecutionBridge {
    /// Refuses the execution unless the resolved instance satisfies this purpose's workload.
    ///
    /// The check is pure control-plane data: it reads the persisted status row and never
    /// touches an adapter, so a refusal costs zero subprocesses. An instance that was never
    /// probed is refused as「尚未探活确认」rather than as a list of denied capabilities —
    /// an unobserved snapshot has denied nothing.
    pub(super) async fn admit_capabilities(
        &self,
        purpose: AgentExecutionPurpose,
        record: &ProviderInstanceRecord,
    ) -> Result<(), AgentExecutionPortError> {
        let cached = self
            .service
            .cached_status(&record.config.instance_id)
            .await
            .map_err(port_error)?;
        let (capabilities, probe_state) = match cached {
            Some(snapshot) => (snapshot.capabilities, snapshot.capability_probe_state),
            // No persisted row at all is the same epistemic state as an unprobed one: nothing
            // has been observed, so nothing may be admitted.
            None => (
                ProviderCapabilities::default(),
                CapabilityProbeState::Unprobed,
            ),
        };
        let admission = admission_for_purpose(purpose, &capabilities, probe_state);
        if admission.allowed {
            return Ok(());
        }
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
        Err(AgentExecutionPortError::UnsupportedCapability {
            purpose: purpose.as_str().to_string(),
            missing,
            unconfirmed: admission.unconfirmed,
        })
    }
}
