use super::*;
use std::sync::Arc;

struct MockKindExtractor;
impl CardExtractor for MockKindExtractor {
    fn brief(&self, _card: &CardInput<'_>) -> Option<String> {
        Some("custom-kind-brief".to_string())
    }
    fn full(&self, _card: &CardInput<'_>) -> String {
        "custom-kind-full".to_string()
    }
}

struct MockRoleExtractor;
impl CardExtractor for MockRoleExtractor {
    fn brief(&self, _card: &CardInput<'_>) -> Option<String> {
        Some("custom-role-brief".to_string())
    }
    fn full(&self, _card: &CardInput<'_>) -> String {
        "custom-role-full".to_string()
    }
}

#[test]
fn test_extractor_registry_priority_routing() {
    let mut reg = CardExtractorRegistry::new();
    reg.register_kind("special.probe", Arc::new(MockKindExtractor));
    reg.register_role(CardRole::Ambient, Arc::new(MockRoleExtractor));

    // 1. exact card_kind wins first
    let card1 = CardInput {
        card_kind: "special.probe",
        semantic_role: Some("ambient"),
        ..Default::default()
    };
    let ext1 = reg.resolve(card1.card_kind, card1.semantic_role);
    assert_eq!(ext1.brief(&card1), Some("custom-kind-brief".to_string()));

    // 2. semantic_role wins over default
    let card2 = CardInput {
        card_kind: "normal.probe",
        semantic_role: Some("ambient"),
        ..Default::default()
    };
    let ext2 = reg.resolve(card2.card_kind, card2.semantic_role);
    assert_eq!(ext2.brief(&card2), Some("custom-role-brief".to_string()));

    // 3. fallback to default extractor
    let card3 = CardInput {
        card_kind: "unregistered.tool",
        semantic_role: Some("unknown_role"),
        command_label: Some("run-tool"),
        ..Default::default()
    };
    let ext3 = reg.resolve(card3.card_kind, card3.semantic_role);
    assert_eq!(ext3.brief(&card3), Some("run-tool".to_string()));
}

#[test]
fn test_default_three_layers_behavior() {
    let reg = CardExtractorRegistry::new();

    let subagent_anchor = SubagentDispatchAnchor {
        child_session_id: Some("01234567-89ab-cdef-0123-456789abcdef".to_string()),
        agent_role: Some("Explore".to_string()),
        title: Some("Explore codebase".to_string()),
    };

    let cards = vec![
        CardInput {
            card_kind: "file_change",
            semantic_role: Some("file_change"),
            file_path: Some("src/main.rs"),
            content: "diff content",
            ..Default::default()
        },
        CardInput {
            card_kind: "command",
            semantic_role: Some("command"),
            command_label: Some("cargo test"),
            status: Some("success"),
            content: "test passing",
            ..Default::default()
        },
        CardInput {
            card_kind: "plan",
            semantic_role: Some("plan"),
            title: Some("Implement feature"),
            content: "Plan details",
            ..Default::default()
        },
        CardInput {
            card_kind: "subagent",
            semantic_role: Some("subagent"),
            anchor: Some(&subagent_anchor),
            ..Default::default()
        },
        CardInput {
            card_kind: "antigravity.ambient",
            semantic_role: Some("ambient"),
            command_label: Some("Read AST"),
            file_path: Some("src/ast.rs"),
            content: "ast content",
            ..Default::default()
        },
        CardInput {
            card_kind: "result",
            semantic_role: Some("result"),
            content: "Final output",
            ..Default::default()
        },
    ];

    // L1: outline layer -> no process activities
    let l1_acts = assemble_turn_activities(cards.clone(), &LAYER_OUTLINE, &reg);
    assert!(
        l1_acts.is_empty(),
        "outline layer must not output process cards"
    );
    assert!(!LAYER_OUTLINE.carries_process());
    assert!(LAYER_OUTLINE.carries_answer());

    // L2: process layer -> only file_change, command, plan, subagent; ambient & result excluded
    let l2_acts = assemble_turn_activities(cards.clone(), &LAYER_PROCESS, &reg);
    assert_eq!(
        l2_acts,
        vec![
            "src/main.rs".to_string(),
            "cargo test".to_string(),
            "Implement feature".to_string(),
            "Subagent(Explore -> 456789ab)".to_string(),
        ]
    );
    assert!(!l2_acts.contains(&"Read AST".to_string()));
    assert!(!l2_acts.contains(&"Final output".to_string()));
    assert!(LAYER_PROCESS.carries_process());
    assert!(!LAYER_PROCESS.carries_answer());

    // L3: detail layer -> includes all cards (ambient, result, etc.) in Full mode
    let l3_acts = assemble_turn_activities(cards, &LAYER_DETAIL, &reg);
    assert_eq!(l3_acts.len(), 6);
    assert!(l3_acts.contains(&"ast content".to_string()));
    assert!(l3_acts.contains(&"Final output".to_string()));
    assert!(LAYER_DETAIL.carries_process());
}

#[test]
fn test_extensible_layers_without_changing_extractors() {
    let reg = CardExtractorRegistry::new();

    let cards = vec![
        CardInput {
            card_kind: "antigravity.ambient",
            semantic_role: Some("ambient"),
            command_label: Some("Search symbol"),
            content: "grep results",
            ..Default::default()
        },
        CardInput {
            card_kind: "result",
            semantic_role: Some("result"),
            content: "Operation summary",
            ..Default::default()
        },
    ];

    // 1. Moving ambient to process layer via LayerSpec configuration table
    let modified_process_layer = LayerSpec::new(
        "process",
        AnswerMode::None,
        &[
            (CardRole::FileChange, CardMode::Brief),
            (CardRole::Plan, CardMode::Brief),
            (CardRole::Command, CardMode::Brief),
            (CardRole::Subagent, CardMode::Brief),
            (CardRole::Ambient, CardMode::Brief),
        ],
        None,
    );

    let acts = assemble_turn_activities(cards.clone(), &modified_process_layer, &reg);
    assert_eq!(acts, vec!["Search symbol".to_string()]);
    assert!(!acts.contains(&"Operation summary".to_string()));

    // 2. Defining a custom 4th layer
    let layer4 = LayerSpec::new(
        "custom_inspect",
        AnswerMode::Digest,
        &[
            (CardRole::Ambient, CardMode::Full),
            (CardRole::Result, CardMode::Full),
        ],
        None,
    );
    let l4_acts = assemble_turn_activities(cards, &layer4, &reg);
    assert_eq!(
        l4_acts,
        vec!["grep results".to_string(), "Operation summary".to_string()]
    );
}

#[test]
fn test_available_layer_ids_and_find() {
    let ids = available_layer_ids();
    assert_eq!(ids, vec!["outline", "process", "detail"]);

    assert!(find_layer("outline").is_some());
    assert!(find_layer("PROCESS").is_some());
    assert!(find_layer("detail").is_some());
    assert!(find_layer("unknown").is_none());
}
