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
    admission_for_purpose, AiBindingRepairReason, AiBusinessBinding, AiBusinessSlot,
    AgentBindingCandidate, Capability, CapabilityAdmission, CapabilityProbeState,
    ProviderInstanceId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::backend::{
    application::{AppError, AppResult},
    infrastructure::app_settings::BackendSettings,
};

/// One candidate instance as the「AI 业务绑定」view must render it for one slot.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiBindingCandidateView {
    pub instance_id: String,
    pub display_name: String,
    pub enabled: bool,
    pub available: bool,
    pub probe_state: CapabilityProbeState,
    /// True only when this instance may be selected for this slot.
    pub selectable: bool,
    /// Capability ids this instance does not provide for this slot. Empty when unprobed.
    pub missing_capabilities: Vec<String>,
    /// True when the instance was refused purely because its snapshot is not confirmed.
    pub unconfirmed: bool,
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
    admission_for_purpose(
        slot.purpose(),
        &candidate.capabilities,
        candidate.capability_probe_state,
    )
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
        enabled: candidate.enabled,
        available: candidate.available,
        probe_state: candidate.capability_probe_state,
        selectable: candidate.enabled && candidate.available && admission.allowed,
        missing_capabilities: admission
            .missing
            .iter()
            .map(|capability| capability.as_str().to_string())
            .collect(),
        unconfirmed: admission.unconfirmed,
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
    if !candidate.available {
        return (Some(AiBindingRepairReason::InstanceUnavailable), Vec::new());
    }
    let admission = candidate_admission(slot, candidate);
    if admission.unconfirmed {
        return (Some(AiBindingRepairReason::CapabilityUnconfirmed), Vec::new());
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
            "绑定的运行时实例当前不可用（未安装或未就绪），请先探活或重新指定".to_string()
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
            view.message
                .unwrap_or_else(|| reason.as_str().to_string())
        ),
        retryable: false,
        details: None,
    })
}

#[cfg(test)]
#[path = "ai_bindings_tests.rs"]
mod tests;
