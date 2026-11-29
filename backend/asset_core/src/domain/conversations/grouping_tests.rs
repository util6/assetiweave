use super::*;
use crate::backend::domain::conversations::ConversationTurn;

fn turn(
    id: &str,
    turn_index: i64,
    prompt: &str,
    turn_kind: Option<&str>,
    parent_turn_id: Option<&str>,
) -> ConversationTurn {
    ConversationTurn {
        id: id.to_string(),
        session_id: "session-1".to_string(),
        turn_index,
        prompt: prompt.to_string(),
        title: None,
        started_at: "1970-01-01T00:00:00+00:00".to_string(),
        ended_at: None,
        imported_at: "2026-10-28T00:00:00Z".to_string(),
        model: None,
        process: None,
        response: None,
        turn_kind: turn_kind.map(str::to_string),
        agent_role: None,
        parent_turn_id: parent_turn_id.map(str::to_string),
        usage: None,
        prompt_kind: None,
        prompt_tag: None,
    }
}

fn member_ids(group: &FoldedTurnGroup<ConversationTurn>) -> Vec<&str> {
    group.iter_turns().map(|turn| turn.id.as_str()).collect()
}

#[test]
fn keeps_short_acknowledgements_as_independent_turns() {
    let groups = fold_legacy_pseudo_turns(vec![
        turn("t1", 0, "How does sync work?", None, None),
        turn("t2", 1, "继续", None, None),
        turn("t3", 2, "OK", None, None),
        turn("t4", 3, "Now export it", None, None),
    ]);

    assert_eq!(groups.len(), 4);
    for (index, group) in groups.iter().enumerate() {
        assert!(group.folded_turns.is_empty());
        assert_eq!(group.turn.id, format!("t{}", index + 1));
    }
}

#[test]
fn folds_subagent_continuation_and_parent_linked_turns_into_owning_turn() {
    let groups = fold_legacy_pseudo_turns(vec![
        turn(
            "conversation-turn-0001",
            0,
            "Please investigate.",
            None,
            None,
        ),
        turn(
            "conversation-turn-0002",
            1,
            "Investigate backend.\nAre columns intact?",
            Some("subagent"),
            Some("conversation-turn-0001"),
        ),
        turn(
            "conversation-turn-0003",
            2,
            "Based on subagent results, proceeding.",
            Some("continuation"),
            Some("conversation-turn-0001"),
        ),
        turn(
            "conversation-turn-0004",
            3,
            "Now explain the final architecture.",
            None,
            None,
        ),
    ]);

    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].turn.id, "conversation-turn-0001");
    assert_eq!(
        member_ids(&groups[0]),
        vec![
            "conversation-turn-0001",
            "conversation-turn-0002",
            "conversation-turn-0003"
        ]
    );
    assert_eq!(groups[1].turn.id, "conversation-turn-0004");
    assert!(groups[1].folded_turns.is_empty());
}

#[test]
fn a_leading_pseudo_turn_starts_its_own_group() {
    let groups = fold_legacy_pseudo_turns(vec![
        turn(
            "t-sub",
            0,
            "Delegation without an owner",
            Some("subagent"),
            None,
        ),
        turn("t-user", 1, "A real prompt", None, None),
    ]);

    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].turn.id, "t-sub");
    assert_eq!(groups[1].turn.id, "t-user");
}

#[test]
fn adversarial_stress_folds_chained_subagents_and_continuations() {
    let mut turns = Vec::new();
    turns.push(turn(
        "conversation-turn-00",
        0,
        "Initial request: analyze whole codebase architecture.",
        None,
        None,
    ));
    for idx in 1..=12 {
        turns.push(turn(
            &format!("conversation-turn-{idx:02}"),
            idx,
            &format!("Subagent {idx} delegation?\nCheck `git status` and unicode ∑."),
            Some("subagent"),
            Some(&format!("conversation-turn-{:02}", idx - 1)),
        ));
    }
    turns.push(turn(
        "conversation-turn-13",
        13,
        "Synthesizing subagent findings.",
        Some("continuation"),
        Some("conversation-turn-00"),
    ));
    turns.push(turn(
        "conversation-turn-14",
        14,
        "Finalizing summary.",
        Some("main_continuation"),
        Some("conversation-turn-00"),
    ));
    turns.push(turn(
        "conversation-turn-15",
        15,
        "Now implement the frontend view.",
        None,
        None,
    ));
    for idx in 16..=18 {
        turns.push(turn(
            &format!("conversation-turn-{idx:02}"),
            idx,
            "Subagent delegation for frontend.",
            Some("agent"),
            Some("conversation-turn-15"),
        ));
    }
    turns.push(turn(
        "conversation-turn-19",
        19,
        "How do we run E2E verification tests?",
        None,
        None,
    ));

    let groups = fold_legacy_pseudo_turns(turns);

    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].turn.id, "conversation-turn-00");
    assert_eq!(groups[0].iter_turns().count(), 15);
    assert_eq!(groups[1].turn.id, "conversation-turn-15");
    assert_eq!(groups[1].iter_turns().count(), 4);
    assert_eq!(groups[2].turn.id, "conversation-turn-19");
    assert_eq!(groups[2].iter_turns().count(), 1);
}

#[test]
fn generic_meta_folding_matches_domain_folding() {
    struct Row {
        id: &'static str,
        kind: Option<&'static str>,
        parent: Option<&'static str>,
    }
    let rows = vec![
        Row {
            id: "t0",
            kind: None,
            parent: None,
        },
        Row {
            id: "t1",
            kind: Some("subagent"),
            parent: Some("t0"),
        },
        Row {
            id: "t2",
            kind: Some("continuation"),
            parent: Some("t0"),
        },
        Row {
            id: "t3",
            kind: None,
            parent: None,
        },
        Row {
            id: "t4",
            kind: None,
            parent: Some("t3"),
        },
    ];

    let groups = fold_legacy_pseudo_turns_with_meta(rows, |row| row.kind, |row| row.parent);

    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].iter_turns().map(|row| row.id).collect::<Vec<_>>(),
        vec!["t0", "t1", "t2"]
    );
    assert_eq!(
        groups[1].iter_turns().map(|row| row.id).collect::<Vec<_>>(),
        vec!["t3", "t4"]
    );
}

#[test]
fn conversation_id_helpers_recognise_legacy_question_short_ids() {
    let short = conversation_id_fragment("conversation-question-0123456789abcdef");
    assert_eq!(short.len(), 8);
    assert_eq!(
        conversation_id_search_term("conversation-question-0123456789abcdef").as_deref(),
        Some("conversation-question-0123456789abcdef")
    );
}
