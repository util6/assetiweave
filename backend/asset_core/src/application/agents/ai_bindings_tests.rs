use super::*;
use agent_contracts::ProviderCapabilities;

fn caps(ephemeral: bool, resume: bool, mcp: bool) -> ProviderCapabilities {
    ProviderCapabilities {
        supports_text_generation: true,
        supports_ephemeral_session: ephemeral,
        supports_native_resume: resume,
        supports_mcp_tools: mcp,
        ..ProviderCapabilities::default()
    }
}

fn candidate(
    id: &str,
    enabled: bool,
    available: bool,
    capabilities: ProviderCapabilities,
    probe_state: CapabilityProbeState,
) -> AgentBindingCandidate {
    AgentBindingCandidate {
        target_id: id.to_string(),
        provider_instance_id: ProviderInstanceId::parse(id).ok(),
        display_name: id.to_string(),
        enabled,
        available,
        capabilities: ProviderCapabilities {
            probe_state,
            ..capabilities
        },
        models: Vec::new(),
        default_model: None,
    }
}

fn settings_with(bindings: serde_json::Value) -> BackendSettings {
    BackendSettings::from_value(&serde_json::json!({ "aiBusinessBindings": bindings }))
        .expect("settings parse")
}

fn bind(slot: AiBusinessSlot, instance: &str, model: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        slot.as_str(): { "providerInstanceId": instance, "modelId": model }
    })
}

#[test]
fn a_healthy_binding_resolves_to_its_own_instance() {
    let settings = settings_with(bind(
        AiBusinessSlot::TranslationCard,
        "opencode",
        Some("model/a"),
    ));
    let candidates = vec![candidate(
        "opencode",
        true,
        true,
        caps(true, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let resolved = resolve_binding(&settings, AiBusinessSlot::TranslationCard, &candidates)
        .expect("healthy binding resolves");
    assert_eq!(resolved.instance_id.as_str(), "opencode");
    assert_eq!(resolved.model.as_deref(), Some("model/a"));
}

#[test]
fn an_empty_model_id_follows_the_instance_default() {
    let settings = settings_with(bind(AiBusinessSlot::MemoryRecall, "codex", None));
    let candidates = vec![candidate(
        "codex",
        true,
        true,
        caps(true, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let resolved = resolve_binding(&settings, AiBusinessSlot::MemoryRecall, &candidates)
        .expect("recall binding resolves");
    assert_eq!(resolved.model, None);
}

#[test]
fn a_missing_instance_never_falls_back_to_another_one() {
    let settings = settings_with(bind(AiBusinessSlot::TranslationCard, "uninstalled", None));
    // A perfectly capable instance exists — it must NOT be substituted in.
    let candidates = vec![candidate(
        "opencode",
        true,
        true,
        caps(true, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let error = resolve_binding(&settings, AiBusinessSlot::TranslationCard, &candidates)
        .expect_err("must not silently switch instances");
    assert_eq!(error.view().code, "ai_binding_needs_repair");
}

#[test]
fn a_disabled_instance_is_reported_not_replaced() {
    let settings = settings_with(bind(AiBusinessSlot::PromptOptimization, "codex", None));
    let candidates = vec![
        candidate(
            "codex",
            false,
            false,
            caps(true, true, true),
            CapabilityProbeState::Confirmed,
        ),
        candidate(
            "opencode",
            true,
            true,
            caps(true, true, true),
            CapabilityProbeState::Confirmed,
        ),
    ];

    let view = bindings_view(&settings, &candidates);
    let slot = view
        .slots
        .iter()
        .find(|slot| slot.slot == "prompt.optimization")
        .expect("slot present");
    assert_eq!(
        slot.repair_reason,
        Some(AiBindingRepairReason::InstanceDisabled)
    );
    assert!(!slot.is_ready());
}

#[test]
fn an_unprobed_instance_is_reported_as_unconfirmed_not_as_missing_capabilities() {
    let settings = settings_with(bind(AiBusinessSlot::MemoryCognition, "antigravity", None));
    let candidates = vec![candidate(
        "antigravity",
        true,
        true,
        caps(false, true, true),
        CapabilityProbeState::Unprobed,
    )];

    let view = bindings_view(&settings, &candidates);
    let slot = &view.slots[2];
    assert_eq!(slot.slot, "memory.cognition");
    assert_eq!(
        slot.repair_reason,
        Some(AiBindingRepairReason::CapabilityUnconfirmed)
    );
    // The unprobed case must not name phantom missing capabilities.
    assert!(slot.missing_capabilities.is_empty());
}

#[test]
fn a_confirmed_instance_without_session_delete_is_refused_for_one_shot_slots() {
    let settings = settings_with(bind(AiBusinessSlot::TranslationCard, "antigravity", None));
    let candidates = vec![candidate(
        "antigravity",
        true,
        true,
        caps(false, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let view = bindings_view(&settings, &candidates);
    let slot = &view.slots[0];
    assert_eq!(
        slot.repair_reason,
        Some(AiBindingRepairReason::CapabilityMissing)
    );
    assert_eq!(
        slot.missing_capabilities,
        vec!["ephemeral_session".to_string()]
    );

    // The same instance stays visible in the candidate list, greyed out with the reason.
    let candidate_view = &slot.candidates[0];
    assert!(!candidate_view.selectable);
    assert_eq!(
        candidate_view.missing_capabilities,
        vec!["ephemeral_session".to_string()]
    );
    assert!(!candidate_view.unconfirmed);
}

#[test]
fn the_same_instance_is_admitted_for_recall_when_it_supports_resume_and_mcp() {
    let settings = settings_with(bind(AiBusinessSlot::MemoryRecall, "antigravity", None));
    // No session/delete, but resume + MCP are enough for the stateful class.
    let candidates = vec![candidate(
        "antigravity",
        true,
        true,
        caps(false, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let view = bindings_view(&settings, &candidates);
    let recall = view
        .slots
        .iter()
        .find(|slot| slot.slot == "memory.recall")
        .expect("recall slot");
    assert_eq!(recall.repair_reason, None);
    assert!(recall.is_ready());
    assert!(recall.candidates[0].selectable);
}

#[test]
fn an_unbound_slot_reports_unbound_rather_than_defaulting() {
    let settings = settings_with(serde_json::json!({}));
    let candidates = vec![candidate(
        "opencode",
        true,
        true,
        caps(true, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let view = bindings_view(&settings, &candidates);
    assert!(view
        .slots
        .iter()
        .all(|slot| slot.repair_reason == Some(AiBindingRepairReason::Unbound)));
    let error = resolve_binding(&settings, AiBusinessSlot::TranslationCard, &candidates)
        .expect_err("unbound slot must not resolve");
    assert_eq!(error.view().code, "ai_binding_needs_repair");
}

#[test]
fn a_legacy_tool_name_that_is_not_an_instance_slug_reports_instance_missing() {
    let settings = settings_with(bind(AiBusinessSlot::TranslationCard, "not a slug!", None));
    let candidates = vec![candidate(
        "opencode",
        true,
        true,
        caps(true, true, true),
        CapabilityProbeState::Confirmed,
    )];

    let view = bindings_view(&settings, &candidates);
    assert_eq!(
        view.slots[0].repair_reason,
        Some(AiBindingRepairReason::InstanceMissing)
    );
}

#[test]
fn the_view_exposes_every_slot_with_its_class_and_requirements() {
    let settings = settings_with(serde_json::json!({}));
    let view = bindings_view(&settings, &[]);

    assert_eq!(view.slots.len(), 4);
    let by_slot = |id: &str| {
        view.slots
            .iter()
            .find(|slot| slot.slot == id)
            .unwrap_or_else(|| panic!("missing slot {id}"))
    };
    assert_eq!(
        by_slot("translation.card").workload_class,
        "stateless_ephemeral"
    );
    assert_eq!(
        by_slot("translation.card").required_capabilities,
        vec![
            "text_generation".to_string(),
            "ephemeral_session".to_string()
        ]
    );
    assert_eq!(
        by_slot("memory.recall").workload_class,
        "stateful_tool_session"
    );
    assert_eq!(
        by_slot("memory.recall").required_capabilities,
        vec!["native_resume".to_string(), "mcp_tools".to_string()]
    );
}

#[test]
fn an_empty_port_is_reported_as_repair_not_as_no_instances() {
    // A port that cannot list candidates must never be read as "anything goes".
    let settings = settings_with(bind(AiBusinessSlot::TranslationCard, "opencode", None));
    let view = bindings_view(&settings, &[]);
    assert_eq!(
        view.slots[0].repair_reason,
        Some(AiBindingRepairReason::InstanceMissing)
    );
}
