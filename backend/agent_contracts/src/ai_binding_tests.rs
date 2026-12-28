use super::*;
use crate::workload::Capability;

#[test]
fn every_slot_has_a_stable_round_trippable_id() {
    for slot in AiBusinessSlot::ALL {
        assert_eq!(AiBusinessSlot::parse(slot.as_str()), Some(slot));
    }
    assert_eq!(AiBusinessSlot::parse("memory.generation"), None);
    assert_eq!(AiBusinessSlot::parse("translation.connection_test"), None);
    assert_eq!(AiBusinessSlot::parse("translation.model_discovery"), None);
}

#[test]
fn there_are_exactly_five_slots() {
    assert_eq!(AiBusinessSlot::ALL.len(), 5);
    let ids: Vec<_> = AiBusinessSlot::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(
        ids,
        [
            "translation.card",
            "prompt.optimization",
            "memory.cognition",
            "memory.recall",
            "external.inference"
        ]
    );
}

#[test]
fn the_four_one_shot_slots_share_the_stateless_ephemeral_class() {
    for slot in [
        AiBusinessSlot::TranslationCard,
        AiBusinessSlot::PromptOptimization,
        AiBusinessSlot::MemoryCognition,
        AiBusinessSlot::ExternalInference,
    ] {
        assert_eq!(slot.workload_class(), AiWorkloadClass::StatelessEphemeral);
        assert_eq!(
            slot.required_capabilities(),
            &[Capability::TextGeneration, Capability::EphemeralSession]
        );
    }
}

#[test]
fn recall_requires_agent_session_and_resume_without_mcp_tools() {
    let slot = AiBusinessSlot::MemoryRecall;
    assert_eq!(slot.workload_class(), AiWorkloadClass::StatefulToolSession);
    assert_eq!(
        slot.required_capabilities(),
        &[Capability::AgentSession, Capability::NativeResume]
    );
    assert!(!slot.required_capabilities().contains(&Capability::McpTools));
    // Recall must NOT demand session deletion: it legitimately keeps multi-turn context.
    assert!(!slot
        .required_capabilities()
        .contains(&Capability::EphemeralSession));
}

#[test]
fn each_slot_maps_onto_a_gated_execution_purpose() {
    for slot in AiBusinessSlot::ALL {
        // Every user-facing slot is capability-gated; none may be a control-plane pseudo
        // purpose that slips past admission.
        assert!(
            slot.purpose().workload_class().is_some(),
            "{} must be gated",
            slot.as_str()
        );
        assert_eq!(
            slot.purpose().workload_class(),
            Some(slot.workload_class()),
            "{} purpose class drifted from its slot class",
            slot.as_str()
        );
    }
}

#[test]
fn prompt_optimization_no_longer_borrows_translation() {
    // Both slots exist and both are gated, but they are distinct slots: the whole point of
    // #407 is that prompt optimization stops silently reusing translation's binding.
    assert_ne!(
        AiBusinessSlot::PromptOptimization.as_str(),
        AiBusinessSlot::TranslationCard.as_str()
    );
    assert_eq!(
        AiBusinessSlot::PromptOptimization.purpose(),
        AgentExecutionPurpose::PromptOptimization
    );
}

#[test]
fn an_empty_model_id_means_follow_the_instance_default() {
    let binding = AiBusinessBinding {
        provider_instance_id: ProviderInstanceId::parse("opencode").ok(),
        model_id: Some("   ".to_string()),
    };
    assert_eq!(binding.pinned_model(), None);

    let pinned = AiBusinessBinding {
        provider_instance_id: ProviderInstanceId::parse("opencode").ok(),
        model_id: Some(" model/a ".to_string()),
    };
    assert_eq!(pinned.pinned_model(), Some("model/a"));

    let unbound = AiBusinessBinding::default();
    assert_eq!(unbound.provider_instance_id, None);
    assert_eq!(unbound.pinned_model(), None);
}

#[test]
fn repair_reasons_have_stable_codes() {
    assert_eq!(AiBindingRepairReason::Unbound.as_str(), "unbound");
    assert_eq!(
        AiBindingRepairReason::InstanceMissing.as_str(),
        "instance_missing"
    );
    assert_eq!(
        AiBindingRepairReason::InstanceDisabled.as_str(),
        "instance_disabled"
    );
    assert_eq!(
        AiBindingRepairReason::InstanceUnavailable.as_str(),
        "instance_unavailable"
    );
    assert_eq!(
        AiBindingRepairReason::CapabilityUnconfirmed.as_str(),
        "capability_unconfirmed"
    );
    assert_eq!(
        AiBindingRepairReason::CapabilityMissing.as_str(),
        "capability_missing"
    );
}
