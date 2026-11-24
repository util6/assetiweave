use super::*;
use crate::backend::domain::memory::{MemoryTreeNode, NodeStatus, TopicEvolutionCommitPayload};
use uuid::Uuid;

#[test]
fn test_project_state_to_markdown_empty() {
    let state = ProjectMemoryState {
        project_slug: "test-slug".to_string(),
        topic_trees: std::collections::HashMap::new(),
        session_watermarks: std::collections::HashMap::new(),
        updated_at: "2026-11-02T12:00:00Z".to_string(),
    };

    let md = project_state_to_markdown(&state);
    assert!(md.contains("project_path: test-slug"));
    assert!(md.contains("# 项目记忆: test-slug"));
    assert!(md.contains("## 🍂 待探索的悬空叶子节点 (Unexplored Branches)"));
    assert!(md.contains("- 暂无待探索分支"));
    assert!(md.contains("## ✅ 已完成的闭环任务 (Completed Tasks)"));
    assert!(md.contains("- 暂无已完成任务"));
}

#[test]
fn test_project_state_to_markdown_populated_and_deterministic() {
    let mut state = ProjectMemoryState::new("assetiweave");
    let node1 = MemoryTreeNode {
        id: "s1#T1".to_string(),
        parent_id: None,
        topic_id: "topic-a".to_string(),
        summary: "Initialize topic tree".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let node2 = MemoryTreeNode {
        id: "s1#T1.1".to_string(),
        parent_id: Some("s1#T1".to_string()),
        topic_id: "topic-a".to_string(),
        summary: "Investigate performance bottleneck".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };

    let payload = TopicEvolutionCommitPayload {
        project_slug: "assetiweave".to_string(),
        topic_id: "topic-a".to_string(),
        topic_name: Some("Topic A".to_string()),
        parent_node_id: None,
        parent_new_status: None,
        new_node: node1,
        unexplored_siblings: vec![node2],
    };
    state.apply_evolution(payload).unwrap();

    let md1 = project_state_to_markdown(&state);
    let md2 = project_state_to_markdown(&state);
    assert_eq!(md1, md2, "Projection must be deterministic");

    assert!(md1
        .contains("- [ ] [s1#T1.1](aiwc://session/s1/turn/1): Investigate performance bottleneck"));
    assert!(md1.contains("- [x] [s1#T1](aiwc://session/s1/turn/1): Initialize topic tree"));
    assert!(md1.contains("### 🏷️ Topic: Topic A"));
}

#[test]
fn test_recent_state_to_markdown_and_one_way_sync() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-proj-test-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone(), "default");

    let mut state = ProjectMemoryState::new("proj-x");
    let node = MemoryTreeNode {
        id: "abc#T5".to_string(),
        parent_id: None,
        topic_id: "t1".to_string(),
        summary: "Completed turn 5".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "abc00000".to_string(),
        turn_index: 5,
        turn_started_at: None,
        created_at: "2026-11-02T10:00:00Z".to_string(),
        updated_at: "2026-11-02T10:00:00Z".to_string(),
    };
    let payload = TopicEvolutionCommitPayload {
        project_slug: "proj-x".to_string(),
        topic_id: "t1".to_string(),
        topic_name: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: node,
        unexplored_siblings: vec![],
    };
    state.apply_evolution(payload).unwrap();

    let mut recent = RecentMemoryState::new();
    recent.upsert_project(state.clone());

    let recent_md = recent_state_to_markdown(&recent);
    assert!(recent_md.contains("Recent Work"));
    assert!(recent_md.contains("## 项目: proj-x"));
    assert!(recent_md.contains("### 🏷️ Topic: t1"));
    assert!(recent_md.contains("- [x] [abc#T5](aiwc://session/abc/turn/5): Completed turn 5"));

    // Sync to disk
    let proj_file = sync_project_markdown(&storage, &state).expect("sync project");
    assert!(proj_file.exists());
    assert_eq!(proj_file, storage.projects_dir().join("proj-x.md"));

    let recent_file = sync_recent_markdown(&storage, &recent).expect("sync recent");
    assert!(recent_file.exists());
    assert_eq!(recent_file, storage.recent_dir().join("latest.md"));

    let read_back_proj = storage
        .read_markdown("projects/proj-x.md")
        .unwrap()
        .unwrap();
    assert!(read_back_proj.contains("# 项目记忆: proj-x"));

    let read_back_recent = storage.read_markdown("recent/latest.md").unwrap().unwrap();
    assert!(read_back_recent.contains("Recent Work"));

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_projection_with_timestamps_parent_and_dismissed_exclusion() {
    let mut state = ProjectMemoryState::new("proj-ts");

    let node_completed = MemoryTreeNode {
        id: "sess1#T1".to_string(),
        parent_id: None,
        topic_id: "core".to_string(),
        summary: "Initialize memory engine".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "sess1".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-04T08:30:00Z".to_string()),
        created_at: "2026-11-04T08:30:00Z".to_string(),
        updated_at: "2026-11-04T08:30:00Z".to_string(),
    };

    let node_unexplored = MemoryTreeNode {
        id: "sess1#T1.1".to_string(),
        parent_id: Some("sess1#T1".to_string()),
        topic_id: "core".to_string(),
        summary: "Explore Tantivy multi-field ranking".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "sess1".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-04T08:30:00+08:00".to_string()),
        created_at: "2026-11-04T08:30:00Z".to_string(),
        updated_at: "2026-11-04T08:30:00Z".to_string(),
    };

    let node_dismissed = MemoryTreeNode {
        id: "sess1#T1.2".to_string(),
        parent_id: Some("sess1#T1".to_string()),
        topic_id: "core".to_string(),
        summary: "Obsolete branch to drop".to_string(),
        status: NodeStatus::Dismissed,
        source_session_id: "sess1".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-04T08:30:00Z".to_string()),
        created_at: "2026-11-04T08:30:00Z".to_string(),
        updated_at: "2026-11-04T08:30:00Z".to_string(),
    };

    let mut topic_tree = crate::backend::domain::memory::TopicTree::new("core", "Core Engine");
    topic_tree
        .nodes
        .insert(node_completed.id.clone(), node_completed);
    topic_tree
        .nodes
        .insert(node_unexplored.id.clone(), node_unexplored);
    topic_tree
        .nodes
        .insert(node_dismissed.id.clone(), node_dismissed);
    state.topic_trees.insert("core".to_string(), topic_tree);

    // 1. Verify project_state_to_markdown
    let proj_md = project_state_to_markdown(&state);

    // Completed node with timestamp, without parent
    assert!(proj_md.contains(
        "- [x] [sess1#T1](aiwc://session/sess1/turn/1): [2026-11-04 08:30] Initialize memory engine\n"
    ));
    // Unexplored node with timestamp and parent
    assert!(
        proj_md.contains("- [ ] [sess1#T1.1](aiwc://session/sess1/turn/1): [2026-11-04 08:30] Explore Tantivy multi-field ranking *(承接自 [sess1#T1])*\n")
    );
    // Dismissed node is EXCLUDED completely
    assert!(!proj_md.contains("sess1#T1.2"));
    assert!(!proj_md.contains("Obsolete branch to drop"));

    // 2. Verify recent_state_to_markdown
    let mut recent = RecentMemoryState::new();
    recent.upsert_project(state);
    let recent_md = recent_state_to_markdown(&recent);

    assert!(recent_md.contains(
        "- [x] [sess1#T1](aiwc://session/sess1/turn/1): [2026-11-04 08:30] Initialize memory engine\n"
    ));
    assert!(
        recent_md.contains("- [ ] [sess1#T1.1](aiwc://session/sess1/turn/1): [2026-11-04 08:30] Explore Tantivy multi-field ranking *(承接自 [sess1#T1])*\n")
    );
    assert!(!recent_md.contains("sess1#T1.2"));
    assert!(!recent_md.contains("Obsolete branch to drop"));
}

#[test]
fn test_projection_tree_ablation_and_checkbox_format() {
    let mut state = ProjectMemoryState::new("proj-ablation");
    let mut tree = crate::backend::domain::memory::TopicTree::new("topic-1", "Feature Exploration");

    let node_parent = MemoryTreeNode {
        id: "p#T1".to_string(),
        parent_id: None,
        topic_id: "topic-1".to_string(),
        summary: "Parent design task".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "p".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-24T12:00:00Z".to_string()),
        created_at: "2026-11-24T12:00:00Z".to_string(),
        updated_at: "2026-11-24T12:00:00Z".to_string(),
    };
    let node_child = MemoryTreeNode {
        id: "c#T2".to_string(),
        parent_id: Some("p#T1".to_string()),
        topic_id: "topic-1".to_string(),
        summary: "Child implementation task".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "c".to_string(),
        turn_index: 2,
        turn_started_at: Some("2026-11-24T13:00:00Z".to_string()),
        created_at: "2026-11-24T13:00:00Z".to_string(),
        updated_at: "2026-11-24T13:00:00Z".to_string(),
    };
    let node_done = MemoryTreeNode {
        id: "d#T1".to_string(),
        parent_id: None,
        topic_id: "topic-1".to_string(),
        summary: "Completed bootstrap".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "d".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-24T11:00:00Z".to_string()),
        created_at: "2026-11-24T11:00:00Z".to_string(),
        updated_at: "2026-11-24T11:00:00Z".to_string(),
    };

    tree.insert_node(node_parent, true);
    tree.insert_node(node_child, false);
    tree.insert_node(node_done, true);
    state.topic_trees.insert("topic-1".to_string(), tree);

    let md = project_state_to_markdown(&state);

    // Completed node must have standard - [x]
    assert!(md
        .contains("- [x] [d#T1](aiwc://session/d/turn/1): [2026-11-24 11:00] Completed bootstrap"));

    // Active child node must have standard - [ ] with *(承接自 [p#T1])*
    assert!(md.contains("- [ ] [c#T2](aiwc://session/c/turn/2): [2026-11-24 13:00] Child implementation task *(承接自 [p#T1])*"));

    // Ablated parent node p#T1 must NOT appear in the unexplored list
    assert!(!md.contains("[p#T1](aiwc://session/p/turn/1)"));
    assert!(!md.contains("Parent design task"));

    // Now mark child as dismissed -> parent p#T1 automatically recovers and appears as - [ ]
    state
        .topic_trees
        .get_mut("topic-1")
        .unwrap()
        .nodes
        .get_mut("c#T2")
        .unwrap()
        .status = NodeStatus::Dismissed;
    let md_recovered = project_state_to_markdown(&state);
    assert!(md_recovered
        .contains("- [ ] [p#T1](aiwc://session/p/turn/1): [2026-11-24 12:00] Parent design task"));
    assert!(!md_recovered.contains("c#T2"));
}
