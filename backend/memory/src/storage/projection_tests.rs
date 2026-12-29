use super::*;
use crate::model::{MemoryTreeNode, NodeStatus, TopicEvolutionCommitPayload};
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
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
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
        project_slug: "assetiweave".to_string(),
        topic_id: "topic-a".to_string(),
        topic_name: Some("Topic A".to_string()),
        topic_description: None,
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
    let storage = MemoryStorage::new_with_root(tmp.clone());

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
        project_slug: "proj-x".to_string(),
        topic_id: "t1".to_string(),
        topic_name: None,
        topic_description: None,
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

    let recent_md = recent_state_to_markdown(&recent);
    assert!(recent_md.contains("Recent Work"));
    assert!(!storage.recent_dir().join("latest.md").exists());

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
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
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
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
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
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: "2026-11-04T08:30:00Z".to_string(),
        updated_at: "2026-11-04T08:30:00Z".to_string(),
    };

    let mut topic_tree = crate::model::TopicTree::new("core", "Core Engine");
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
    let mut tree = crate::model::TopicTree::new("topic-1", "Feature Exploration");

    let node_parent = MemoryTreeNode {
        id: "p#T1".to_string(),
        parent_id: None,
        topic_id: "topic-1".to_string(),
        summary: "Parent design task".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "p".to_string(),
        turn_index: 1,
        turn_started_at: Some("2026-11-24T12:00:00Z".to_string()),
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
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
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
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
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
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

#[test]
fn test_projection_t01_kind_description_and_todo_visibility() {
    use crate::model::{MemoryNodeKind, MemoryNodeTodo, TodoVerdict};

    let mut state = ProjectMemoryState::new("proj-t01");
    let mut tree = crate::model::TopicTree::new("t1", "Memory Schema");
    tree.description = Some("统一状态机与常驻 Todo 块".to_string());

    tree.insert_node(
        MemoryTreeNode {
            id: "u1#T1".to_string(),
            parent_id: None,
            topic_id: "t1".to_string(),
            summary: "接入批提交原语".to_string(),
            status: NodeStatus::Unexplored,
            source_session_id: "u1".to_string(),
            turn_index: 1,
            turn_started_at: Some("2026-12-28T09:00:00Z".to_string()),
            kind: Some(MemoryNodeKind::Task),
            context: Some("重构 memory.cognition".to_string()),
            detail: Some("不应在未探索节点重复输出".to_string()),
            status_reason: None,
            resolved_by_session_id: None,
            todo: Some(MemoryNodeTodo {
                why_pending: "等待 T03 完成后联调".to_string(),
                next_step: "在 commit.rs 切换批量原子提交".to_string(),
                verdict: TodoVerdict::Unverified,
                reality_note: None,
                checked_at: None,
                checked_git_head: None,
            }),
            created_at: "2026-12-28T09:00:00Z".to_string(),
            updated_at: "2026-12-28T09:00:00Z".to_string(),
        },
        true,
    );
    tree.insert_node(
        MemoryTreeNode {
            id: "c1#T2".to_string(),
            parent_id: None,
            topic_id: "t1".to_string(),
            summary: "禁止 MemoryNodeKind::Todo".to_string(),
            status: NodeStatus::Completed,
            source_session_id: "c1".to_string(),
            turn_index: 2,
            turn_started_at: Some("2026-12-28T10:00:00Z".to_string()),
            kind: Some(MemoryNodeKind::Decision),
            context: Some("避免双状态机".to_string()),
            detail: Some("活跃 Todo 等价于 status == unexplored".to_string()),
            status_reason: Some("方案已锁定".to_string()),
            resolved_by_session_id: Some("c1".to_string()),
            todo: Some(MemoryNodeTodo {
                why_pending: "已完成不应渲染".to_string(),
                next_step: "已完成不应渲染".to_string(),
                verdict: TodoVerdict::Unverified,
                reality_note: None,
                checked_at: None,
                checked_git_head: None,
            }),
            created_at: "2026-12-28T10:00:00Z".to_string(),
            updated_at: "2026-12-28T10:00:00Z".to_string(),
        },
        true,
    );
    state.topic_trees.insert("t1".to_string(), tree);

    let md = project_state_to_markdown(&state);
    assert!(md.contains("> 统一状态机与常驻 Todo 块\n"));
    assert!(md.contains(
        "- [ ] [u1#T1](aiwc://session/u1/turn/1): [2026-12-28 09:00] [任务] 接入批提交原语\n"
    ));
    assert!(md.contains("  - 前因：重构 memory.cognition\n"));
    assert!(md.contains("  - 搁置：等待 T03 完成后联调\n"));
    assert!(md.contains("  - 下一步：在 commit.rs 切换批量原子提交\n"));
    assert!(md.contains("- [x] [c1#T2](aiwc://session/c1/turn/2): [2026-12-28 10:00] [决策] 禁止 MemoryNodeKind::Todo\n"));
    assert!(md.contains("  - 依据：活跃 Todo 等价于 status == unexplored\n"));
    assert!(md.contains("  - 结论：方案已锁定\n"));
    assert!(!md.contains("已完成不应渲染"));
}
