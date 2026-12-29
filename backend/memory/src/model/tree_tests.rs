use super::*;

#[test]
fn test_node_status_conversions() {
    assert_eq!(NodeStatus::Completed.as_str(), "completed");
    assert_eq!(NodeStatus::Continued.as_str(), "continued");
    assert_eq!(NodeStatus::Unexplored.as_str(), "unexplored");
    assert_eq!(NodeStatus::Dismissed.as_str(), "dismissed");

    assert_eq!(NodeStatus::Completed.to_string(), "completed");
    assert_eq!(NodeStatus::Dismissed.to_string(), "dismissed");
    assert_eq!(
        "completed".parse::<NodeStatus>().unwrap(),
        NodeStatus::Completed
    );
    assert_eq!(
        "continued".parse::<NodeStatus>().unwrap(),
        NodeStatus::Continued
    );
    assert_eq!(
        "unexplored".parse::<NodeStatus>().unwrap(),
        NodeStatus::Unexplored
    );
    assert_eq!(
        "dismissed".parse::<NodeStatus>().unwrap(),
        NodeStatus::Dismissed
    );
    assert_eq!(
        "DISMISSED".parse::<NodeStatus>().unwrap(),
        NodeStatus::Dismissed
    );
    assert_eq!(
        serde_json::to_string(&NodeStatus::Dismissed).unwrap(),
        "\"dismissed\""
    );
    assert_eq!(
        serde_json::from_str::<NodeStatus>("\"dismissed\"").unwrap(),
        NodeStatus::Dismissed
    );
    assert!("invalid".parse::<NodeStatus>().is_err());
}

#[test]
fn test_node_id_format_and_parse() {
    let id1 = MemoryTreeNode::format_id("098b0c4b", 13, None);
    assert_eq!(id1, "098b0c4b#T13");

    let parsed1 = MemoryTreeNode::parse_id(&id1).expect("parse id1");
    assert_eq!(parsed1, ("098b0c4b".to_string(), 13, None));

    let id2 = MemoryTreeNode::format_id("098b0c4b", 13, Some(2));
    assert_eq!(id2, "098b0c4b#T13.2");

    let parsed2 = MemoryTreeNode::parse_id(&id2).expect("parse id2");
    assert_eq!(parsed2, ("098b0c4b".to_string(), 13, Some(2)));

    assert!(MemoryTreeNode::parse_id("invalid_id").is_none());
    assert!(MemoryTreeNode::parse_id("short#T").is_none());
    assert!(MemoryTreeNode::parse_id("#T13").is_none());
}

#[test]
fn test_json_serde_roundtrip() {
    let node = MemoryTreeNode {
        id: "73c20273#T1".to_string(),
        parent_id: None,
        topic_id: "acp-migration".to_string(),
        summary: "Refactor ACP executor".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "session-uuid-12345678".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-02T09:59:00Z".to_string()),
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };

    let json = serde_json::to_string(&node).expect("serialize node");
    assert!(json.contains("\"status\":\"completed\""));
    assert!(json.contains("\"turn_started_at\":\"2026-11-02T09:59:00Z\""));
    let deserialized: MemoryTreeNode = serde_json::from_str(&json).expect("deserialize node");
    assert_eq!(deserialized, node);
    assert_eq!(deserialized.short_id(), "73c20273");
}

#[test]
fn test_memory_tree_node_backward_compatibility_without_turn_started_at() {
    // Old schema without turn_started_at field must deserialize gracefully to None
    let old_json = r#"{
        "id": "73c20273#T1",
        "parent_id": null,
        "topic_id": "acp-migration",
        "summary": "Refactor ACP executor",
        "status": "completed",
        "source_session_id": "session-uuid-12345678",
        "turn_index": 1,
        "created_at": "2026-11-02T10:00:00Z",
        "updated_at": "2026-11-02T10:00:00Z"
    }"#;
    let node: MemoryTreeNode = serde_json::from_str(old_json).expect("deserialize old json");
    assert_eq!(node.turn_started_at, None);
    assert_eq!(node.status, NodeStatus::Completed);

    // Explicit null turn_started_at must also deserialize to None
    let null_json = r#"{
        "id": "73c20273#T1",
        "topic_id": "acp-migration",
        "summary": "Refactor ACP executor",
        "status": "dismissed",
        "source_session_id": "session-uuid-12345678",
        "turn_index": 1,
        "turn_started_at": null,
        "created_at": "2026-11-02T10:00:00Z",
        "updated_at": "2026-11-02T10:00:00Z"
    }"#;
    let node_null: MemoryTreeNode =
        serde_json::from_str(null_json).expect("deserialize null field json");
    assert_eq!(node_null.turn_started_at, None);
    assert_eq!(node_null.status, NodeStatus::Dismissed);
}

#[test]
fn test_project_memory_state_apply_evolution_root_and_child() {
    let mut state = ProjectMemoryState::new("assetiweave");
    assert_eq!(state.project_slug, "assetiweave");
    assert!(state.topic_trees.is_empty());
    assert!(state.session_watermarks.is_empty());

    // 1. Commit root evolution turn
    let root_node = MemoryTreeNode {
        id: "s1#T1".to_string(),
        parent_id: None,
        topic_id: "auth-rewrite".to_string(),
        summary: "Design new auth pipeline".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "session-001".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };

    let unexplored_sib = MemoryTreeNode {
        id: "s1#T1.1".to_string(),
        parent_id: None,
        topic_id: "auth-rewrite".to_string(),
        summary: "Investigate OAuth provider compatibility".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "session-001".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };

    let payload1 = TopicEvolutionCommitPayload {
        project_slug: "assetiweave".to_string(),
        topic_id: "auth-rewrite".to_string(),
        topic_name: Some("Authentication System Rewrite".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: root_node,
        unexplored_siblings: vec![unexplored_sib],
    };

    let res1 = state.apply_evolution(payload1).expect("commit root");
    assert_eq!(res1.committed_node_id, "s1#T1");
    assert_eq!(res1.unexplored_node_ids, vec!["s1#T1.1".to_string()]);
    assert_eq!(state.get_watermark("session-001"), Some(1));

    let tree = state.topic_trees.get("auth-rewrite").expect("tree exists");
    assert_eq!(tree.topic_name, "Authentication System Rewrite");
    assert!(tree.root_node_ids.contains(&"s1#T1".to_string()));
    assert_eq!(tree.nodes.len(), 2);
    assert_eq!(
        tree.nodes.get("s1#T1").unwrap().status,
        NodeStatus::Completed
    );
    assert_eq!(
        tree.nodes.get("s1#T1.1").unwrap().status,
        NodeStatus::Unexplored
    );

    // 2. Commit child evolution extending the unexplored branch
    let child_node = MemoryTreeNode {
        id: "s2#T2".to_string(),
        parent_id: Some("s1#T1.1".to_string()),
        topic_id: "auth-rewrite".to_string(),
        summary: "Implemented OAuth Google provider".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "session-002".to_string(),
        turn_index: 2,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T11:00:00Z".to_string(),
        updated_at: "2026-11-02T11:00:00Z".to_string(),
    };

    let payload2 = TopicEvolutionCommitPayload {
        project_slug: "assetiweave".to_string(),
        topic_id: "auth-rewrite".to_string(),
        topic_name: None,
        topic_description: None,
        parent_node_id: Some("s1#T1.1".to_string()),
        parent_new_status: None,
        new_node: child_node,
        unexplored_siblings: vec![],
    };

    let res2 = state.apply_evolution(payload2).expect("commit child");
    assert_eq!(res2.committed_node_id, "s2#T2");
    assert_eq!(res2.parent_node_id, Some("s1#T1.1".to_string()));
    assert_eq!(state.get_watermark("session-002"), Some(2));

    let tree = state.topic_trees.get("auth-rewrite").expect("tree exists");
    // Under #248 tree ablation: parent s1#T1.1 is Unexplored, but ablated by child s2#T2
    assert_eq!(
        tree.nodes.get("s1#T1.1").unwrap().status,
        NodeStatus::Unexplored
    );
    assert!(tree.is_node_ablated("s1#T1.1"));
    assert_eq!(
        tree.nodes.get("s2#T2").unwrap().status,
        NodeStatus::Completed
    );
    assert_eq!(
        tree.nodes.get("s2#T2").unwrap().parent_id,
        Some("s1#T1.1".to_string())
    );
}

#[test]
fn test_recent_memory_state_upsert() {
    let mut recent = RecentMemoryState::new();
    let mut p1 = ProjectMemoryState::new("proj-1");
    p1.set_watermark("sess-1", 5);

    recent.upsert_project(p1);
    assert_eq!(recent.projects.len(), 1);
    assert_eq!(
        recent
            .projects
            .get("proj-1")
            .unwrap()
            .get_watermark("sess-1"),
        Some(5)
    );
}

#[test]
fn test_short_id_utf8_multibyte_safety() {
    let node = MemoryTreeNode {
        id: "custom_id".to_string(),
        parent_id: None,
        topic_id: "topic".to_string(),
        summary: "test".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "会话测试-12345".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    // Must safely take 8 Unicode characters without slicing mid-codepoint panic
    let short = node.short_id();
    assert_eq!(short, "会话测试-123");
}

#[test]
fn test_watermark_monotonicity() {
    let mut state = ProjectMemoryState::new("proj-wm");
    state.set_watermark("sess-a", 10);
    assert_eq!(state.get_watermark("sess-a"), Some(10));

    // Regressive watermark update must be ignored
    state.set_watermark("sess-a", 5);
    assert_eq!(state.get_watermark("sess-a"), Some(10));

    // Higher watermark must advance
    state.set_watermark("sess-a", 15);
    assert_eq!(state.get_watermark("sess-a"), Some(15));
}

#[test]
fn test_watermark_short_and_full_id_matching() {
    let mut state = ProjectMemoryState::new("proj-wm-match");
    let full_id =
        "conversation-session-404625a62bfb60489a0f2e0fb069df8a2ccd33bd423e954fbe1ba23e383528ba";
    let short_id = "404625a6";

    // When stored by short_id, full_id query must hit
    state.set_watermark(short_id, 5);
    assert_eq!(state.get_watermark(short_id), Some(5));
    assert_eq!(state.get_watermark(full_id), Some(5));

    // When stored by full_id, short_id query must hit
    let full_id_2 =
        "conversation-session-48ef40184b97d12f23f0149f638e3e690048c96ecf36dabed993c580e5c541b4";
    let short_id_2 = "48ef4018";
    state.set_watermark(full_id_2, 11);
    assert_eq!(state.get_watermark(full_id_2), Some(11));
    assert_eq!(state.get_watermark(short_id_2), Some(11));
}

#[test]
fn test_watermark_full_id_collision_isolation() {
    let mut state = ProjectMemoryState::new("proj-wm-collision");
    let full_a = format!("conversation-session-404625a6{}", "a".repeat(56));
    let full_b = format!("conversation-session-404625a6{}", "b".repeat(56));
    let full_unseen = format!("conversation-session-404625a6{}", "c".repeat(56));

    state.set_watermark(&full_a, 4);
    state.set_watermark(&full_b, 9);

    assert_eq!(state.get_watermark(&full_a), Some(4));
    assert_eq!(state.get_watermark(&full_b), Some(9));
    assert_eq!(state.get_watermark(&full_unseen), None);
    assert_eq!(state.get_watermark("404625a6"), Some(9));
}

#[test]
fn test_validate_parent_node_must_exist() {
    let mut state = ProjectMemoryState::new("proj-orphan");
    let node = MemoryTreeNode {
        id: "s1#T1".to_string(),
        parent_id: Some("nonexistent_parent".to_string()),
        topic_id: "topic-1".to_string(),
        summary: "Orphan node".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "sess-1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let payload = TopicEvolutionCommitPayload {
        project_slug: "proj-orphan".to_string(),
        topic_id: "topic-1".to_string(),
        topic_name: None,
        topic_description: None,
        parent_node_id: Some("nonexistent_parent".to_string()),
        parent_new_status: None,
        new_node: node,
        unexplored_siblings: vec![],
    };
    let err = state.apply_evolution(payload).unwrap_err();
    assert!(err.contains("parent node not found in topic tree"));
}

#[test]
fn test_protect_progressed_sibling_nodes() {
    let mut state = ProjectMemoryState::new("proj-sibling");
    let root = MemoryTreeNode {
        id: "r1#T1".to_string(),
        parent_id: None,
        topic_id: "topic-s".to_string(),
        summary: "Root".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let sib = MemoryTreeNode {
        id: "r1#T1.1".to_string(),
        parent_id: None,
        topic_id: "topic-s".to_string(),
        summary: "Sibling 1".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let payload1 = TopicEvolutionCommitPayload {
        project_slug: "proj-sibling".to_string(),
        topic_id: "topic-s".to_string(),
        topic_name: None,
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: root.clone(),
        unexplored_siblings: vec![sib.clone()],
    };
    state.apply_evolution(payload1.clone()).unwrap();

    // Progress sibling to Completed
    let child = MemoryTreeNode {
        id: "r2#T2".to_string(),
        parent_id: Some("r1#T1.1".to_string()),
        topic_id: "topic-s".to_string(),
        summary: "Child".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "s2".to_string(),
        turn_index: 2,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T11:00:00Z".to_string(),
        updated_at: "2026-11-02T11:00:00Z".to_string(),
    };
    let payload2 = TopicEvolutionCommitPayload {
        project_slug: "proj-sibling".to_string(),
        topic_id: "topic-s".to_string(),
        topic_name: None,
        topic_description: None,
        parent_node_id: Some("r1#T1.1".to_string()),
        parent_new_status: Some(NodeStatus::Completed),
        new_node: child,
        unexplored_siblings: vec![],
    };
    state.apply_evolution(payload2).unwrap();

    let tree = state.topic_trees.get("topic-s").unwrap();
    assert_eq!(
        tree.nodes.get("r1#T1.1").unwrap().status,
        NodeStatus::Completed
    );

    // Re-commit payload1 with unexplored sibling
    state.apply_evolution(payload1).unwrap();

    let tree2 = state.topic_trees.get("topic-s").unwrap();
    assert_eq!(
        tree2.nodes.get("r1#T1.1").unwrap().status,
        NodeStatus::Completed
    );
}

#[test]
fn test_protect_dismissed_nodes_from_resurrection() {
    let mut state = ProjectMemoryState::new("proj-dismissed");
    let root = MemoryTreeNode {
        id: "d1#T1".to_string(),
        parent_id: None,
        topic_id: "topic-d".to_string(),
        summary: "Root".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let sib = MemoryTreeNode {
        id: "d1#T1.1".to_string(),
        parent_id: None,
        topic_id: "topic-d".to_string(),
        summary: "Sibling to be dismissed".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let payload = TopicEvolutionCommitPayload {
        project_slug: "proj-dismissed".to_string(),
        topic_id: "topic-d".to_string(),
        topic_name: None,
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: root.clone(),
        unexplored_siblings: vec![sib.clone()],
    };
    state.apply_evolution(payload.clone()).unwrap();

    // Mark sibling as Dismissed
    {
        let tree = state.topic_trees.get_mut("topic-d").unwrap();
        let node = tree.nodes.get_mut("d1#T1.1").unwrap();
        node.status = NodeStatus::Dismissed;
    }

    // Re-commit payload containing unexplored sibling with the same ID
    state.apply_evolution(payload).unwrap();

    // Node must stay Dismissed, not resurrected to Unexplored
    let tree = state.topic_trees.get("topic-d").unwrap();
    assert_eq!(
        tree.nodes.get("d1#T1.1").unwrap().status,
        NodeStatus::Dismissed
    );
}

#[test]
fn test_tree_ablation_pure_function() {
    let mut nodes = HashMap::new();
    let parent = MemoryTreeNode {
        id: "p#T1".to_string(),
        parent_id: None,
        topic_id: "t".to_string(),
        summary: "Parent".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "p".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T10:00:00Z".to_string(),
        updated_at: "2026-11-24T10:00:00Z".to_string(),
    };
    nodes.insert(parent.id.clone(), parent);

    // No children -> not ablated
    assert!(!is_node_ablated("p#T1", &nodes));

    // Add unexplored child -> ablated
    let child = MemoryTreeNode {
        id: "c#T2".to_string(),
        parent_id: Some("p#T1".to_string()),
        topic_id: "t".to_string(),
        summary: "Child".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "c".to_string(),
        turn_index: 2,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T10:00:00Z".to_string(),
        updated_at: "2026-11-24T10:00:00Z".to_string(),
    };
    nodes.insert(child.id.clone(), child);
    assert!(is_node_ablated("p#T1", &nodes));
    assert!(!is_node_ablated("c#T2", &nodes));

    // When child is dismissed -> parent recovers
    nodes.get_mut("c#T2").unwrap().status = NodeStatus::Dismissed;
    assert!(!is_node_ablated("p#T1", &nodes));
}

#[test]
fn test_tree_ablation_unexplored_parent_child_and_dismissed_recovery() {
    // Acceptance criterion:
    // 未完成父节点 A 挂接未完成子节点 B 时，前沿视图仅展示 - [ ] B ；当 B 被标为 dismissed 后， - [ ] A 自动恢复可见。
    let mut tree = TopicTree::new("t", "Topic");
    let node_a = MemoryTreeNode {
        id: "a#T1".to_string(),
        parent_id: None,
        topic_id: "t".to_string(),
        summary: "Task A".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "a".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T10:00:00Z".to_string(),
        updated_at: "2026-11-24T10:00:00Z".to_string(),
    };
    let node_b = MemoryTreeNode {
        id: "b#T2".to_string(),
        parent_id: Some("a#T1".to_string()),
        topic_id: "t".to_string(),
        summary: "Task B".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "b".to_string(),
        turn_index: 2,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T10:00:00Z".to_string(),
        updated_at: "2026-11-24T10:00:00Z".to_string(),
    };
    tree.insert_node(node_a, true);
    tree.insert_node(node_b, false);

    // Only B should be in active unexplored nodes
    let active = tree.active_unexplored_nodes();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "b#T2");

    // Mark B as dismissed -> A recovers
    tree.nodes.get_mut("b#T2").unwrap().status = NodeStatus::Dismissed;
    let active_recovered = tree.active_unexplored_nodes();
    assert_eq!(active_recovered.len(), 1);
    assert_eq!(active_recovered[0].id, "a#T1");
}

#[test]
fn test_completed_parent_with_new_demand_child_both_preserved() {
    // Acceptance criterion:
    // 已完成节点 A 下面挂接新需求节点 B 时， - [x] A 与 - [ ] B 同时保留，互不覆盖。
    let mut tree = TopicTree::new("t", "Topic");
    let node_a = MemoryTreeNode {
        id: "a#T1".to_string(),
        parent_id: None,
        topic_id: "t".to_string(),
        summary: "Task A".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "a".to_string(),
        turn_index: 1,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T10:00:00Z".to_string(),
        updated_at: "2026-11-24T10:00:00Z".to_string(),
    };
    let node_b = MemoryTreeNode {
        id: "b#T2".to_string(),
        parent_id: Some("a#T1".to_string()),
        topic_id: "t".to_string(),
        summary: "Task B".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "b".to_string(),
        turn_index: 2,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T10:00:00Z".to_string(),
        updated_at: "2026-11-24T10:00:00Z".to_string(),
    };
    tree.insert_node(node_a, true);
    tree.insert_node(node_b, false);

    let completed = tree.completed_nodes();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].id, "a#T1");

    let active = tree.active_unexplored_nodes();
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, "b#T2");
}

#[test]
fn test_multibranch_sibling_leaves_independence() {
    // Acceptance criterion:
    // 多叉树下某会话有 4 个独立未完成叶子，承接解决其中第 1 个后，其余 3 个未完成叶子完整保留在待办视图中。
    let mut tree = TopicTree::new("t", "Topic");
    for i in 1..=4 {
        let node = MemoryTreeNode {
            id: format!("sess#T1.{}", i),
            parent_id: None,
            topic_id: "t".to_string(),
            summary: format!("Branch {}", i),
            status: NodeStatus::Unexplored,
            source_session_id: "sess".to_string(),
            turn_index: 1,
            turn_started_at: None,
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: "2026-11-24T10:00:00Z".to_string(),
            updated_at: "2026-11-24T10:00:00Z".to_string(),
        };
        tree.insert_node(node, true);
    }
    assert_eq!(tree.active_unexplored_nodes().len(), 4);

    // Resolve branch 1 by advancing it with a child node
    let child_1 = MemoryTreeNode {
        id: "sess2#T2".to_string(),
        parent_id: Some("sess#T1.1".to_string()),
        topic_id: "t".to_string(),
        summary: "Implemented branch 1".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "sess2".to_string(),
        turn_index: 2,
        turn_started_at: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-24T11:00:00Z".to_string(),
        updated_at: "2026-11-24T11:00:00Z".to_string(),
    };
    tree.insert_node(child_1, false);

    // Active nodes must now have child_1, sess#T1.2, sess#T1.3, sess#T1.4 (4 nodes total; sess#T1.1 is ablated)
    let active = tree.active_unexplored_nodes();
    let ids: Vec<&str> = active.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids, vec!["sess#T1.2", "sess#T1.3", "sess#T1.4", "sess2#T2"]);
    assert!(!ids.contains(&"sess#T1.1"));
}

#[test]
fn test_historical_continued_nodes_deserialization_and_exclusion() {
    // Acceptance criterion:
    // 历史 JSON 中的 continued 节点可无损反序列化读取，且平滑视为历史中间节点
    let json = r#"{
        "id": "old#T1",
        "parent_id": null,
        "topic_id": "legacy",
        "summary": "Historical node",
        "status": "continued",
        "source_session_id": "legacy-session",
        "turn_index": 1,
        "created_at": "2026-10-01T10:00:00Z",
        "updated_at": "2026-10-01T10:00:00Z"
    }"#;
    let node: MemoryTreeNode = serde_json::from_str(json).expect("deserialize continued node");
    assert_eq!(node.status, NodeStatus::Continued);

    let mut tree = TopicTree::new("legacy", "Legacy Topic");
    tree.insert_node(node, true);

    // Continued node is neither active unexplored nor completed
    assert!(tree.active_unexplored_nodes().is_empty());
    assert!(tree.completed_nodes().is_empty());
}

#[test]
fn test_t01_schema_compat_kind_todo_and_merge_legacy() {
    // 1. Legacy node JSON without any T01 optional fields deserializes cleanly.
    let legacy_json = r#"{
        "id": "old#T2",
        "parent_id": null,
        "topic_id": "legacy",
        "summary": "Legacy without new fields",
        "status": "unexplored",
        "source_session_id": "legacy-session",
        "turn_index": 2,
        "created_at": "2026-10-01T10:00:00Z",
        "updated_at": "2026-10-01T10:00:00Z"
    }"#;
    let legacy_node: MemoryTreeNode =
        serde_json::from_str(legacy_json).expect("deserialize legacy node");
    assert_eq!(legacy_node.kind, None);
    assert_eq!(legacy_node.context, None);
    assert_eq!(legacy_node.detail, None);
    assert_eq!(legacy_node.status_reason, None);
    assert_eq!(legacy_node.resolved_by_session_id, None);
    assert_eq!(legacy_node.todo, None);

    // 2. MemoryNodeKind rejects `todo` (active todo is strictly status == unexplored).
    assert!(serde_json::from_str::<MemoryNodeKind>("\"todo\"").is_err());
    assert_eq!(
        serde_json::from_str::<MemoryNodeKind>("\"pitfall\"").unwrap(),
        MemoryNodeKind::Pitfall
    );
    assert_eq!(TodoVerdict::default(), TodoVerdict::Unverified);

    // 3. Round-trip with topic_description and full MemoryNodeTodo.
    let mut state = ProjectMemoryState::new("proj-a");
    let rich_node = MemoryTreeNode {
        id: "aaaa#T1".to_string(),
        parent_id: None,
        topic_id: "t1".to_string(),
        summary: "补齐批提交回滚".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "sess-a".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-12-28T10:00:00Z".to_string()),
        kind: Some(MemoryNodeKind::Pitfall),
        context: Some("避免半成品写入磁盘".to_string()),
        detail: Some("先全内存校验".to_string()),
        status_reason: None,
        resolved_by_session_id: None,
        todo: Some(MemoryNodeTodo {
            why_pending: "等待调用方迁移".to_string(),
            next_step: "接入 memory.cognition".to_string(),
            verdict: TodoVerdict::Unverified,
            reality_note: Some("尚未检查仓库".to_string()),
            checked_at: None,
            checked_git_head: None,
        }),
        created_at: "2026-12-28T10:00:00Z".to_string(),
        updated_at: "2026-12-28T10:00:00Z".to_string(),
    };
    state
        .apply_evolution(TopicEvolutionCommitPayload {
            project_slug: "proj-a".to_string(),
            topic_id: "t1".to_string(),
            topic_name: Some("批提交".to_string()),
            topic_description: Some("确保状态与水位原子提交".to_string()),
            parent_node_id: None,
            parent_new_status: None,
            new_node: rich_node,
            unexplored_siblings: vec![],
        })
        .unwrap();

    let json = serde_json::to_string(&state).unwrap();
    let decoded: ProjectMemoryState = serde_json::from_str(&json).unwrap();
    assert_eq!(
        decoded.topic_trees["t1"].description.as_deref(),
        Some("确保状态与水位原子提交")
    );
    assert_eq!(
        decoded.topic_trees["t1"].nodes["aaaa#T1"]
            .todo
            .as_ref()
            .unwrap()
            .verdict,
        TodoVerdict::Unverified
    );

    // 4. merge_legacy preserves non-empty description and fills missing node metadata
    //    without copying stale todo onto a completed winner.
    let mut target = ProjectMemoryState::new("proj-a");
    let mut empty_tree = TopicTree::new("t1", "批提交");
    empty_tree.insert_node(
        MemoryTreeNode {
            id: "aaaa#T1".to_string(),
            parent_id: None,
            topic_id: "t1".to_string(),
            summary: "补齐批提交回滚".to_string(),
            status: NodeStatus::Completed,
            source_session_id: "sess-a".to_string(),
            turn_index: 1,
            turn_started_at: Some("2026-12-28T10:00:00Z".to_string()),
            kind: None,
            context: None,
            detail: None,
            status_reason: Some("已完成".to_string()),
            resolved_by_session_id: None,
            todo: None,
            created_at: "2026-12-28T10:00:00Z".to_string(),
            updated_at: "2026-12-28T12:00:00Z".to_string(),
        },
        true,
    );
    target.topic_trees.insert("t1".to_string(), empty_tree);
    target.merge_legacy(decoded);
    let merged_tree = &target.topic_trees["t1"];
    assert_eq!(
        merged_tree.description.as_deref(),
        Some("确保状态与水位原子提交")
    );
    let merged_node = &merged_tree.nodes["aaaa#T1"];
    assert_eq!(merged_node.status, NodeStatus::Completed);
    assert_eq!(merged_node.kind, Some(MemoryNodeKind::Pitfall));
    assert_eq!(merged_node.context.as_deref(), Some("避免半成品写入磁盘"));
    assert_eq!(merged_node.todo, None);
}
