//! Resolution of the four AI business binding slots against the live control plane (#407).
//!
//! This is the **business boundary** half of the two-layer migration. The pure layer in
//! `app_settings_canonical` converges the nine legacy action keys into four slots but cannot
//! see the control-plane instance list; this module can, and it is the only place that
//! decides whether a persisted binding is usable.
//!
//! Two rules are absolute here:
//! 1. **No silent substitution.** A bound instance that is missing, disabled, unprobed or
//!    capability-insufficient produces a [`AiBindingRepairReason`] — never another instance.
//! 2. **No driver-name branching.** Every verdict comes from
//!    [`agent_contracts::admission_for_purpose`] reading contract fields only.

use agent_contracts::{
    admission_for_purpose, AgentBindingCandidate, AgentBindingQuotaSummary, AiBindingRepairReason,
    AiBusinessBinding, AiBusinessSlot, Capability, CapabilityAdmission, CapabilityProbeState,
    ConnectivityStatus, ProviderInstanceId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::{
    application::{AppError, AppResult},
    infrastructure::app_settings::BackendSettings,
};

/// Compact quota digest of one candidate's tightest cached window.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBindingQuotaSummaryView {
    pub label: String,
    pub kind: String,
    pub used_percent: u8,
    pub remaining_percent: u8,
}

impl From<&AgentBindingQuotaSummary> for AiBindingQuotaSummaryView {
    fn from(summary: &AgentBindingQuotaSummary) -> Self {
        Self {
            label: summary.label.clone(),
            kind: serde_json::to_value(summary.kind)
                .ok()
                .and_then(|value| value.as_str().map(str::to_string))
                .unwrap_or_else(|| "other".to_string()),
            used_percent: summary.used_percent,
            remaining_percent: summary.remaining_percent,
        }
    }
}

/// One candidate instance as the「AI 业务绑定」view must render it for one slot.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBindingCandidateView {
    pub instance_id: String,
    pub display_name: String,
    /// Engine brand. Display grouping only — never a gate.
    pub driver: String,
    /// Engine display name for the picker group header.
    pub driver_label: String,
    pub account_identifier: Option<String>,
    pub storage_layout: String,
    /// Free-text subscription tag. Pure display; never a closed enum, never a gate.
    pub plan_label: Option<String>,
    pub is_default_for_driver: bool,
    pub quota_summary: Option<AiBindingQuotaSummaryView>,
    pub enabled: bool,
    pub available: bool,
    /// The control plane holds no positive evidence that this instance is disconnected.
    pub connected: bool,
    /// Canonical 5-state connectivity verdict from the control plane.
    pub connectivity_status: ConnectivityStatus,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub models_retained: bool,
    pub cooldown_until: Option<String>,
    pub probe_state: CapabilityProbeState,
    /// True only when this instance may be selected for this slot.
    pub selectable: bool,
    /// Capability ids this instance does not provide for this slot. Empty when unprobed.
    pub missing_capabilities: Vec<String>,
    /// True when the instance was refused purely because its snapshot is not confirmed.
    pub unconfirmed: bool,
    /// True when the engine declares traceless single-turn execution.
    pub supports_ephemeral_session: bool,
    /// True when the engine advertises protocol-level `session/delete`.
    pub supports_native_session_delete: bool,
    /// Model list with favourite-pinning and hidden filtering already applied.
    pub models: Vec<AiBindingModelOption>,
    /// The instance's configured default model, when it has one.
    pub default_model: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBindingModelOption {
    pub slug: String,
    pub name: String,
    pub is_default: bool,
}

/// Why the net list hid a candidate, grouped by the single blocking reason.
///
/// The picker never renders a greyed row: it shows this breakdown as one quiet helper line
/// under the control instead.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBindingHiddenCandidates {
    pub total: usize,
    pub disabled: usize,
    pub unavailable: usize,
    pub disconnected: usize,
    pub unconfirmed: usize,
    pub capability_missing: usize,
}

/// The resolved state of one slot.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBindingSlotView {
    pub slot: String,
    pub workload_class: String,
    pub required_capabilities: Vec<String>,
    /// Persisted instance id, verbatim. `null` when the slot has never been bound.
    pub provider_instance_id: Option<String>,
    /// Persisted model override; `null` means "follow the instance default model".
    pub model_id: Option<String>,
    /// `null` when the binding is healthy.
    pub repair_reason: Option<AiBindingRepairReason>,
    /// Capability ids the bound instance does not provide (empty unless capability-gated out).
    pub missing_capabilities: Vec<String>,
    /// Human-facing diagnosis driven entirely by the fields above.
    pub message: Option<String>,
    /// Every control-plane instance, with the slot-specific admission verdict attached.
    pub candidates: Vec<AiBindingCandidateView>,
    /// Candidates the net list must not render, counted by blocking reason.
    pub hidden_candidates: AiBindingHiddenCandidates,
}

impl AiBindingSlotView {
    /// True when the slot can be dispatched right now.
    pub fn is_ready(&self) -> bool {
        self.repair_reason.is_none()
    }
}

/// Full read model behind the「AI 业务绑定」view.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBusinessBindingsView {
    pub slots: Vec<AiBindingSlotView>,
}

/// One resolved, dispatchable binding.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedAiBinding {
    pub slot: AiBusinessSlot,
    pub instance_id: ProviderInstanceId,
    /// `None` means "follow the instance default model".
    pub model: Option<String>,
}

/// Reads a slot's persisted binding out of the canonical settings document.
///
/// Returns `None` for an unbound slot; the caller turns that into
/// [`AiBindingRepairReason::Unbound`] rather than picking a default instance.
pub fn persisted_binding(
    settings: &BackendSettings,
    slot: AiBusinessSlot,
) -> Option<AiBusinessBinding> {
    let stored = settings.ai_business_binding(slot)?;
    let instance_id = stored.provider_instance_id.trim();
    if instance_id.is_empty() {
        return None;
    }
    Some(AiBusinessBinding {
        provider_instance_id: ProviderInstanceId::parse(instance_id).ok(),
        model_id: stored
            .model_id
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .map(str::to_string),
    })
}

/// Evaluates one candidate against one slot's declared capability requirements.
pub fn candidate_admission(
    slot: AiBusinessSlot,
    candidate: &AgentBindingCandidate,
) -> CapabilityAdmission {
    admission_for_purpose(slot.purpose(), &candidate.capabilities)
}

/// Projects one candidate into the slot-specific view the UI renders.
pub fn candidate_view(
    slot: AiBusinessSlot,
    candidate: &AgentBindingCandidate,
) -> AiBindingCandidateView {
    let admission = candidate_admission(slot, candidate);
    let instance_id = candidate
        .provider_instance_id
        .as_ref()
        .map(|id| id.to_string())
        .unwrap_or_else(|| candidate.target_id.clone());
    AiBindingCandidateView {
        instance_id,
        display_name: candidate.display_name.clone(),
        driver: candidate.driver.as_str().to_string(),
        driver_label: candidate.driver.display_name().to_string(),
        account_identifier: candidate.account_identifier.clone(),
        storage_layout: candidate.storage_layout.as_str().to_string(),
        plan_label: candidate.plan_label.clone(),
        is_default_for_driver: candidate.is_default_for_driver,
        quota_summary: candidate.quota_summary.as_ref().map(Into::into),
        enabled: candidate.enabled,
        available: candidate.available,
        connected: candidate.connected,
        connectivity_status: candidate.connectivity_status,
        error_code: candidate.error_code.clone(),
        error_message: candidate.error_message.clone(),
        models_retained: candidate.models_retained,
        cooldown_until: candidate.cooldown_until.map(|value| value.to_rfc3339()),
        probe_state: candidate.capabilities.probe_state,
        // The net-list gate: enabled, reachable, connected, canonically dispatch-ready **and**
        // admitted for this slot.
        selectable: candidate.enabled
            && candidate.available
            && candidate.connected
            && candidate.connectivity_status.is_dispatch_ready()
            && admission.allowed,
        missing_capabilities: admission
            .missing
            .iter()
            .map(|capability| capability.as_str().to_string())
            .collect(),
        unconfirmed: admission.unconfirmed,
        supports_ephemeral_session: candidate.capabilities.supports_ephemeral_session,
        supports_native_session_delete: candidate.capabilities.supports_native_session_delete,
        models: candidate
            .models
            .iter()
            .map(|model| AiBindingModelOption {
                slug: model.slug.clone(),
                name: model.name.clone(),
                is_default: model.is_default,
            })
            .collect(),
        default_model: candidate.default_model.clone(),
    }
}

/// Counts the candidates a net-list picker must not render, bucketed by blocking reason.
///
/// The order is the same one [`candidate_disabled_reason`] reports, so the helper line under
/// the control never claims a reason the candidate list would disagree with.
fn count_hidden(candidates: &[AiBindingCandidateView]) -> AiBindingHiddenCandidates {
    let mut hidden = AiBindingHiddenCandidates::default();
    for candidate in candidates {
        let Some(reason) = candidate_disabled_reason(candidate) else {
            continue;
        };
        hidden.total += 1;
        match reason {
            "disabled" => hidden.disabled += 1,
            "unavailable" => hidden.unavailable += 1,
            "disconnected" => hidden.disconnected += 1,
            "unconfirmed" => hidden.unconfirmed += 1,
            _ => hidden.capability_missing += 1,
        }
    }
    hidden
}

/// The single blocking reason a candidate is not selectable, or `None` when it is.
pub fn candidate_disabled_reason(candidate: &AiBindingCandidateView) -> Option<&'static str> {
    if candidate.selectable {
        return None;
    }
    if !candidate.enabled {
        return Some("disabled");
    }
    if !candidate.available {
        return Some("unavailable");
    }
    if !candidate.connected {
        return Some("disconnected");
    }
    if candidate.unconfirmed {
        return Some("unconfirmed");
    }
    Some("capability_missing")
}

/// Builds the full read model for the bindings view.
pub fn bindings_view(
    settings: &BackendSettings,
    candidates: &[AgentBindingCandidate],
) -> AiBusinessBindingsView {
    AiBusinessBindingsView {
        slots: AiBusinessSlot::ALL
            .into_iter()
            .map(|slot| slot_view(settings, slot, candidates))
            .collect(),
    }
}

fn slot_view(
    settings: &BackendSettings,
    slot: AiBusinessSlot,
    candidates: &[AgentBindingCandidate],
) -> AiBindingSlotView {
    let persisted = persisted_binding(settings, slot);
    let candidate_views: Vec<AiBindingCandidateView> = candidates
        .iter()
        .map(|candidate| candidate_view(slot, candidate))
        .collect();

    let (provider_instance_id, model_id) = match &persisted {
        Some(binding) => (
            binding
                .provider_instance_id
                .as_ref()
                .map(|id| id.to_string()),
            binding.model_id.clone(),
        ),
        None => (None, None),
    };

    let (repair_reason, missing_capabilities) = diagnose(slot, persisted.as_ref(), candidates);

    AiBindingSlotView {
        slot: slot.as_str().to_string(),
        workload_class: slot.workload_class().as_str().to_string(),
        required_capabilities: slot
            .required_capabilities()
            .iter()
            .map(|capability: &Capability| capability.as_str().to_string())
            .collect(),
        provider_instance_id,
        model_id,
        repair_reason,
        missing_capabilities: missing_capabilities.clone(),
        message: repair_reason.map(|reason| repair_message(reason, &missing_capabilities)),
        hidden_candidates: count_hidden(&candidate_views),
        candidates: candidate_views,
    }
}

/// Classifies a persisted binding against the live instance list.
fn diagnose(
    slot: AiBusinessSlot,
    persisted: Option<&AiBusinessBinding>,
    candidates: &[AgentBindingCandidate],
) -> (Option<AiBindingRepairReason>, Vec<String>) {
    let Some(binding) = persisted else {
        return (Some(AiBindingRepairReason::Unbound), Vec::new());
    };
    let Some(instance_id) = binding.provider_instance_id.as_ref() else {
        // A legacy tool name that is not even a valid instance slug can never resolve.
        return (Some(AiBindingRepairReason::InstanceMissing), Vec::new());
    };
    let Some(candidate) = candidates
        .iter()
        .find(|candidate| candidate.provider_instance_id.as_ref() == Some(instance_id))
    else {
        return (Some(AiBindingRepairReason::InstanceMissing), Vec::new());
    };
    if !candidate.enabled {
        return (Some(AiBindingRepairReason::InstanceDisabled), Vec::new());
    }
    if candidate.connectivity_status == ConnectivityStatus::Error || !candidate.available {
        return (Some(AiBindingRepairReason::InstanceUnavailable), Vec::new());
    }
    // A bound account that explicitly reported itself unauthenticated is just as unusable as
    // an uninstalled one — and just as ineligible for silent substitution.
    if candidate.connectivity_status == ConnectivityStatus::AuthRequired || !candidate.connected {
        return (Some(AiBindingRepairReason::InstanceUnavailable), Vec::new());
    }
    let admission = candidate_admission(slot, candidate);
    if admission.unconfirmed || candidate.connectivity_status == ConnectivityStatus::Unverified {
        return (
            Some(AiBindingRepairReason::CapabilityUnconfirmed),
            Vec::new(),
        );
    }
    if !admission.missing.is_empty() {
        return (
            Some(AiBindingRepairReason::CapabilityMissing),
            admission
                .missing
                .iter()
                .map(|capability| capability.as_str().to_string())
                .collect(),
        );
    }
    (None, Vec::new())
}

fn repair_message(reason: AiBindingRepairReason, missing: &[String]) -> String {
    match reason {
        AiBindingRepairReason::Unbound => "尚未绑定运行时实例".to_string(),
        AiBindingRepairReason::InstanceMissing => {
            "绑定的运行时实例已不存在（已卸载或已改名），请重新指定".to_string()
        }
        AiBindingRepairReason::InstanceDisabled => {
            "绑定的运行时实例已被停用，请重新启用或重新指定".to_string()
        }
        AiBindingRepairReason::InstanceUnavailable => {
            "绑定的运行时实例当前不可用（未安装、未就绪或账号已退出登录），请先探活或重新指定"
                .to_string()
        }
        AiBindingRepairReason::CapabilityUnconfirmed => {
            "绑定的运行时实例尚未探活确认能力，请先执行一次主动探活".to_string()
        }
        AiBindingRepairReason::CapabilityMissing => format!(
            "绑定的运行时实例不满足该业务的必需能力：{}",
            missing.join("、")
        ),
    }
}

/// Resolves a slot into a dispatchable binding, or an explicit repair error.
///
/// This never falls back to another instance — that is the entire contract of #407.
pub fn resolve_binding(
    settings: &BackendSettings,
    slot: AiBusinessSlot,
    candidates: &[AgentBindingCandidate],
) -> AppResult<ResolvedAiBinding> {
    let view = slot_view(settings, slot, candidates);
    let Some(reason) = view.repair_reason else {
        let instance_id = view
            .provider_instance_id
            .as_deref()
            .and_then(|id| ProviderInstanceId::parse(id).ok())
            .ok_or_else(|| {
                AppError::Conflict(format!(
                    "ai_binding_needs_repair: {} binding instance id is not a valid slug",
                    slot.as_str()
                ))
            })?;
        return Ok(ResolvedAiBinding {
            slot,
            instance_id,
            model: view.model_id,
        });
    };
    Err(AppError::Domain {
        code: "ai_binding_needs_repair".to_string(),
        message: format!(
            "ai_binding_needs_repair: {} — {}",
            slot.as_str(),
            view.message.unwrap_or_else(|| reason.as_str().to_string())
        ),
        retryable: false,
        details: None,
    })
}

#[cfg(test)]
#[path = "ai_bindings_tests.rs"]
mod tests;
