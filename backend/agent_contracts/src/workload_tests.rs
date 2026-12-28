use super::*;
use crate::provider::ProviderCapabilities;

/// Builds a capability set in one confirmation state.
fn caps(probe_state: CapabilityProbeState, fields: ProviderCapabilities) -> ProviderCapabilities {
    ProviderCapabilities {
        probe_state,
        ..fields
    }
}

fn confirmed(fields: ProviderCapabilities) -> CapabilityAdmission {
    evaluate_requirements(
        AiWorkloadClass::StatelessEphemeral.required_capabilities(),
        &caps(CapabilityProbeState::Confirmed, fields),
    )
}

#[test]
fn unprobed_snapshot_never_reads_as_supported() {
    let capabilities = caps(
        CapabilityProbeState::Unprobed,
        ProviderCapabilities {
            supports_text_generation: true,
            supports_ephemeral_session: true,
            ..ProviderCapabilities::default()
        },
    );
    let admission = evaluate_requirements(
        AiWorkloadClass::StatelessEphemeral.required_capabilities(),
        &capabilities,
    );

    assert!(!admission.allowed);
    assert!(admission.unconfirmed);
    assert!(
        admission.missing.is_empty(),
        "an unprobed snapshot has denied nothing, so it must not fabricate missing items"
    );
}

#[test]
fn version_changed_snapshot_is_refused_until_reprobed() {
    let capabilities = caps(
        CapabilityProbeState::VersionChangedNeedsRevalidation,
        ProviderCapabilities {
            supports_text_generation: true,
            supports_ephemeral_session: true,
            ..ProviderCapabilities::default()
        },
    );
    let admission = evaluate_requirements(
        AiWorkloadClass::StatelessEphemeral.required_capabilities(),
        &capabilities,
    );

    assert!(!admission.allowed);
    assert!(admission.unconfirmed);
    assert!(CapabilityProbeState::VersionChangedNeedsRevalidation.needs_revalidation());
    assert!(!CapabilityProbeState::VersionChangedNeedsRevalidation.is_confirmed());
}

#[test]
fn stateless_ephemeral_requires_text_generation_and_traceless_execution() {
    let text_only = ProviderCapabilities {
        supports_text_generation: true,
        ..ProviderCapabilities::default()
    };
    let admission = confirmed(text_only);
    assert!(!admission.allowed);
    assert_eq!(admission.missing_ids(), vec!["ephemeral_session"]);

    let full = ProviderCapabilities {
        supports_text_generation: true,
        supports_ephemeral_session: true,
        ..ProviderCapabilities::default()
    };
    let admission = confirmed(full);
    assert!(admission.allowed);
    assert!(admission.missing.is_empty());
    assert!(!admission.unconfirmed);
}

#[test]
fn stateful_tool_session_does_not_require_session_deletion_or_mcp_tools() {
    let capabilities = caps(
        CapabilityProbeState::Confirmed,
        ProviderCapabilities {
            supports_agent_session: true,
            supports_native_resume: true,
            supports_mcp_tools: false,
            // Deliberately no session delete: a multi-turn recall session may persist.
            supports_native_session_delete: false,
            supports_ephemeral_session: false,
            ..ProviderCapabilities::default()
        },
    );
    let admission = evaluate_requirements(
        AiWorkloadClass::StatefulToolSession.required_capabilities(),
        &capabilities,
    );

    assert!(admission.allowed);
    assert!(admission.missing.is_empty());
}

#[test]
fn every_purpose_maps_to_its_declared_workload_class() {
    for purpose in [
        AgentExecutionPurpose::Translation,
        AgentExecutionPurpose::PromptOptimization,
        AgentExecutionPurpose::ExternalInference,
        AgentExecutionPurpose::SessionMemory,
        AgentExecutionPurpose::MemoryGeneration,
        AgentExecutionPurpose::ProjectMemory,
        AgentExecutionPurpose::GlobalMemory,
    ] {
        assert_eq!(
            purpose.workload_class(),
            Some(AiWorkloadClass::StatelessEphemeral),
            "{purpose:?} must be a stateless ephemeral workload"
        );
    }
    assert_eq!(
        AgentExecutionPurpose::Recall.workload_class(),
        Some(AiWorkloadClass::StatefulToolSession)
    );
    assert_eq!(AgentExecutionPurpose::ConnectionTest.workload_class(), None);
    assert_eq!(AgentExecutionPurpose::ModelDiscovery.workload_class(), None);
}

#[test]
fn control_plane_purposes_are_never_capability_gated() {
    let admission = admission_for_purpose(
        AgentExecutionPurpose::ModelDiscovery,
        &ProviderCapabilities::default(),
    );

    assert!(admission.allowed);
    assert!(admission.required.is_empty());
    assert!(!admission.unconfirmed);
}

#[test]
fn missing_capabilities_names_the_denied_items_only() {
    let capabilities = caps(
        CapabilityProbeState::Confirmed,
        ProviderCapabilities {
            supports_agent_session: true,
            supports_native_resume: false,
            ..ProviderCapabilities::default()
        },
    );
    let missing = missing_capabilities(AgentExecutionPurpose::Recall, &capabilities);

    assert_eq!(missing, vec![Capability::NativeResume]);
}

#[test]
fn reserved_class_accepts_a_declared_combination() {
    let required = [
        Capability::StructuredQuestions,
        Capability::ImageInput,
        Capability::NativeFork,
    ];
    let capabilities = caps(
        CapabilityProbeState::Confirmed,
        ProviderCapabilities {
            supports_structured_questions: true,
            supports_image_input: true,
            ..ProviderCapabilities::default()
        },
    );
    let admission = evaluate_requirements(&required, &capabilities);

    assert!(!admission.allowed);
    assert_eq!(admission.missing_ids(), vec!["native_fork"]);
}

#[test]
fn permission_approval_is_the_union_of_the_three_approval_channels() {
    let none = ProviderCapabilities::default();
    assert!(!Capability::PermissionApproval.is_supported_by(&none));

    let file_change_only = ProviderCapabilities {
        supports_file_change_approval: true,
        ..ProviderCapabilities::default()
    };
    assert!(Capability::PermissionApproval.is_supported_by(&file_change_only));
}

#[test]
fn capability_identifiers_are_stable_and_unique() {
    let mut seen = std::collections::BTreeSet::new();
    for capability in Capability::ALL {
        assert!(
            seen.insert(capability.as_str()),
            "duplicate capability identifier {}",
            capability.as_str()
        );
    }
    assert_eq!(Capability::ALL.len(), 17);
    assert_eq!(seen.len(), Capability::ALL.len());
    assert!(seen.contains("native_system_instruction"));
    assert!(seen.contains("structured_json_output"));
}

#[test]
fn native_system_and_structured_output_capabilities_map_to_contract_fields() {
    let caps = ProviderCapabilities {
        supports_native_system_instruction: true,
        supports_native_structured_output: false,
        ..ProviderCapabilities::default()
    };
    assert!(Capability::NativeSystemInstruction.is_supported_by(&caps));
    assert!(!Capability::StructuredJsonOutput.is_supported_by(&caps));
}

#[test]
fn admission_roundtrips_json_for_the_frontend_gate() {
    let admission = CapabilityAdmission {
        allowed: false,
        required: vec![Capability::TextGeneration, Capability::EphemeralSession],
        missing: vec![Capability::EphemeralSession],
        probe_state: CapabilityProbeState::Confirmed,
        unconfirmed: false,
    };
    let json = serde_json::to_value(&admission).expect("serialize admission");
    assert_eq!(json["missing"][0], "ephemeral_session");
    assert_eq!(json["probe_state"], "confirmed");

    let decoded: CapabilityAdmission = serde_json::from_value(json).expect("deserialize");
    assert_eq!(decoded, admission);
}
