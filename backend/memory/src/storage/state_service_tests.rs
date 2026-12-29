use super::*;
use crate::model::{MemoryTreeNode, NodeStatus, TopicTree};
use crate::params::MemoryRecentQueryParams;
use crate::test_support::AppService;
use uuid::Uuid;

fn make_test_node(
    id: &str,
    status: NodeStatus,
    ts: Option<String>,
    summary: &str,
) -> MemoryTreeNode {
    let now = ts
        .clone()
        .unwrap_or_else(|| "2026-11-02T10:00:00Z".to_string());
    MemoryTreeNode {
        id: id.to_string(),
        parent_id: None,
        topic_id: "t1".to_string(),
        summary: summary.to_string(),
        status,
        source_session_id: "s1".to_string(),
        turn_index: 1,
        turn_started_at: ts,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

#[tokio::test]
async fn test_state_service_commit_evolution_and_watermarks() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-state-srv-{}", Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let _tenant_id = "default";
    let storage = service.memory_storage();

    // 1. Watermark initially None
    assert_eq!(
        service
            .check_memory_session_watermark("test-proj", "session-100")
            .await
            .unwrap(),
        None
    );

    // 2. Advance watermark independently
    service
        .advance_memory_session_watermark("test-proj", "session-100", 3)
        .await
        .unwrap();
    assert_eq!(
        service
            .check_memory_session_watermark("test-proj", "session-100")
            .await
            .unwrap(),
        Some(3)
    );

    // 3. Commit topic evolution
    let root_node = MemoryTreeNode {
        id: "s1#T1".to_string(),
        parent_id: None,
        topic_id: "compiler".to_string(),
        summary: "Build syntax parser".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "session-100".to_string(),
        turn_index: 4,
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
        topic_id: "compiler".to_string(),
        summary: "Explore LLVM JIT backend".to_string(),
        status: NodeStatus::Unexplored,
        source_session_id: "session-100".to_string(),
        turn_index: 4,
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
        project_slug: "test-proj".to_string(),
        topic_id: "compiler".to_string(),
        topic_name: Some("Compiler Core".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: root_node,
        unexplored_siblings: vec![unexplored_sib],
    };

    let result = service
        .commit_memory_topic_evolution(payload)
        .await
        .unwrap();
    assert_eq!(result.committed_node_id, "s1#T1");
    assert_eq!(result.unexplored_node_ids, vec!["s1#T1.1".to_string()]);

    assert_eq!(
        service
            .check_memory_session_watermark("test-proj", "session-100")
            .await
            .unwrap(),
        Some(4)
    );

    let proj_state = service
        .get_project_memory_state("test-proj")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(proj_state.project_slug, "test-proj");
    assert_eq!(proj_state.get_watermark("session-100"), Some(4));
    let committed_node = proj_state
        .topic_trees
        .get("compiler")
        .unwrap()
        .nodes
        .get("s1#T1")
        .unwrap();
    assert!(committed_node.turn_started_at.is_some());

    let proj_md = storage
        .read_markdown("projects/test-proj.md")
        .unwrap()
        .unwrap();
    assert!(proj_md.contains("# 项目记忆: test-proj"));
    assert!(proj_md.contains("[s1#T1](aiwc://session/s1/turn/4)"));
    assert!(proj_md.contains("[s1#T1.1](aiwc://session/s1/turn/4)"));

    assert!(
        !storage.state_recent_file().exists(),
        "commit must not create .state/recent.json"
    );
    assert!(
        storage.read_markdown("recent/latest.md").unwrap().is_none(),
        "commit must not create recent/latest.md"
    );

    let last_sync = storage.read_last_sync().unwrap().unwrap();
    assert!(last_sync.nodes.iter().any(|n| n.node_id == "s1#T1"));
    assert!(last_sync.nodes.iter().any(|n| n.node_id == "s1#T1.1"));

    let recent_view = service
        .query_recent_memory_snapshot_with_storage(
            crate::params::MemoryRecentQueryParams {
                all: true,
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(recent_view.status, crate::model::RecentMemoryStatus::Ready);
    assert!(recent_view
        .snapshot
        .unwrap()
        .projects
        .iter()
        .any(|p| p.project_key == "test-proj"));
    assert!(recent_view.last_sync.is_some());

    std::fs::remove_dir_all(tmp).ok();
}

#[tokio::test]
async fn test_auto_fill_turn_started_at_from_sqlite() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-autofill-{}", Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let _tenant_id = "default";
    let storage = service.memory_storage();

    let (autofill_canon, autofill_head) =
        ::conversations::test_support::seed_three_tier_session_sqlx(
            service.db.pool(),
            &::conversations::test_support::SeedSessionRow {
                kind: conversations::ConversationRecordKind::Session,
                id_hint: "sess-autofill-1",
                source_id: "src-1",
                adapter_id: "claude-desktop",
                external_id: "ext-1",
                title: "Autofill Test",
                started_at: Some("2026-10-24T10:00:00Z"),
                updated_at: Some("2026-10-24T10:00:00Z"),
                created_at: "2026-10-24T10:00:00Z",
                imported_at: "2026-10-24T10:00:00Z",
                ..Default::default()
            },
        )
        .await
        .unwrap();

    ::conversations::test_support::seed_three_tier_turn_sqlx(
        service.db.pool(),
        &::conversations::test_support::SeedTurnRow {
            kind: conversations::ConversationRecordKind::Session,
            session_id: autofill_head,
            canonical_session_id: &autofill_canon,
            turn_index: 1,
            started_at: "2026-10-24T10:05:00Z",
            imported_at: "2026-10-24T10:05:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let mut node1 = make_test_node("sess1#T1", NodeStatus::Completed, None, "Turn 1 summary");
    node1.source_session_id = autofill_canon.clone();
    node1.turn_index = 1;

    let mut sib1 = make_test_node(
        "sess1#T1.1",
        NodeStatus::Unexplored,
        None,
        "Sibling 1 summary",
    );
    sib1.source_session_id = autofill_canon.clone();
    sib1.turn_index = 2; // Not in turns, falls back to session

    let payload = TopicEvolutionCommitPayload {
        project_slug: "proj-autofill".to_string(),
        topic_id: "t1".to_string(),
        topic_name: Some("Autofill".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: node1,
        unexplored_siblings: vec![sib1],
    };

    service
        .commit_memory_topic_evolution_to(payload, &storage)
        .await
        .unwrap();

    let state = service
        .get_project_memory_state_in("proj-autofill", &storage)
        .await
        .unwrap()
        .unwrap();
    let tree = state.topic_trees.get("t1").unwrap();
    let n1 = tree.nodes.get("sess1#T1").unwrap();
    let s1 = tree.nodes.get("sess1#T1.1").unwrap();

    assert_eq!(n1.turn_started_at.as_deref(), Some("2026-10-24T10:05:00Z"));
    assert_eq!(s1.turn_started_at.as_deref(), Some("2026-10-24T10:00:00Z"));

    std::fs::remove_dir_all(tmp).ok();
}

#[tokio::test]
async fn test_windowing_recent_slice_and_cutoff_behavior() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-cutoff-{}", Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let _tenant_id = "default";
    let storage = service.memory_storage();

    let now = chrono::Utc::now();
    let ts_100h_ago = (now - chrono::Duration::hours(100)).to_rfc3339();
    let ts_36h_ago = (now - chrono::Duration::hours(36)).to_rfc3339();
    let ts_10h_ago = (now - chrono::Duration::hours(10)).to_rfc3339();
    let ts_now = now.to_rfc3339();

    // Project 1: has all 4 types of nodes
    let mut proj1 = ProjectMemoryState::new("proj-main");
    let mut tree1 = TopicTree::new("t1", "Topic Main");

    let unex_100h = make_test_node(
        "node#unex-100h",
        NodeStatus::Unexplored,
        Some(ts_100h_ago),
        "100h unex",
    );
    let comp_36h = make_test_node(
        "node#comp-36h",
        NodeStatus::Completed,
        Some(ts_36h_ago.clone()),
        "36h comp",
    );
    let comp_10h = make_test_node(
        "node#comp-10h",
        NodeStatus::Completed,
        Some(ts_10h_ago),
        "10h comp",
    );
    let dismissed_node = make_test_node(
        "node#dismissed",
        NodeStatus::Dismissed,
        Some(ts_now),
        "Dismissed",
    );

    tree1.nodes.insert(unex_100h.id.clone(), unex_100h);
    tree1.nodes.insert(comp_36h.id.clone(), comp_36h);
    tree1.nodes.insert(comp_10h.id.clone(), comp_10h);
    tree1
        .nodes
        .insert(dismissed_node.id.clone(), dismissed_node);
    proj1.topic_trees.insert("t1".to_string(), tree1);

    storage
        .write_project_state_atomic("proj-main", &proj1)
        .unwrap();
    sync_project_markdown(&storage, &proj1).unwrap();

    // Project 2: ONLY has a 36h Completed node (for project-level pruning verification)
    let mut proj2 = ProjectMemoryState::new("proj-old-only");
    let mut tree2 = TopicTree::new("t2", "Topic Old Only");
    let comp_old_only = make_test_node(
        "node#old-only",
        NodeStatus::Completed,
        Some(ts_36h_ago),
        "Only 36h",
    );
    tree2.nodes.insert(comp_old_only.id.clone(), comp_old_only);
    proj2.topic_trees.insert("t2".to_string(), tree2);

    storage
        .write_project_state_atomic("proj-old-only", &proj2)
        .unwrap();
    sync_project_markdown(&storage, &proj2).unwrap();

    // Verify 1: Project Markdown for proj-main excludes Dismissed but keeps Unexplored and Completed
    let main_md = storage
        .read_markdown("projects/proj-main.md")
        .unwrap()
        .unwrap();
    assert!(main_md.contains("node#unex-100h"));
    assert!(main_md.contains("node#comp-36h"));
    assert!(main_md.contains("node#comp-10h"));
    assert!(!main_md.contains("node#dismissed"));

    // Verify 2: .state/projects/proj-main.json STILL contains dismissed node
    let proj_json = storage.read_project_state("proj-main").unwrap().unwrap();
    assert!(proj_json
        .topic_trees
        .get("t1")
        .unwrap()
        .nodes
        .contains_key("node#dismissed"));

    // Verify 3: 24h window (pure time slice: only nodes within last 24h)
    let (recent_24h, recent_md_24h) = service
        .query_recent_memory_markdown_and_snapshot_with_storage(
            MemoryRecentQueryParams {
                window: Some("24h".to_string()),
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();

    let snap_24 = recent_24h.snapshot.expect("snapshot exists");
    let proj_24 = snap_24
        .projects
        .iter()
        .find(|p| p.project_key == "proj-main");
    assert!(proj_24.is_some());
    let proj_24 = proj_24.unwrap();
    let topic_24 = proj_24.topics.iter().find(|t| t.topic_id == "t1").unwrap();
    let node_ids_24: Vec<&str> = topic_24.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(!node_ids_24.contains(&"node#unex-100h"));
    assert!(node_ids_24.contains(&"node#comp-10h"));
    assert!(!node_ids_24.contains(&"node#comp-36h"));
    assert!(!node_ids_24.contains(&"node#dismissed"));

    assert!(!recent_md_24h.contains("node#unex-100h"));
    assert!(recent_md_24h.contains("node#comp-10h"));
    assert!(!recent_md_24h.contains("node#comp-36h"));
    assert!(!recent_md_24h.contains("node#dismissed"));

    // Project-level pruning: proj-old-only has 0 nodes within 24h -> completely pruned!
    assert!(!snap_24
        .projects
        .iter()
        .any(|p| p.project_key == "proj-old-only"));
    assert!(!recent_md_24h.contains("proj-old-only"));

    // Verify 4: 72h window (pure time slice: comp-10h and comp-36h in, unex-100h out)
    let (recent_72h, recent_md_72h) = service
        .query_recent_memory_markdown_and_snapshot_with_storage(
            MemoryRecentQueryParams {
                window: Some("72h".to_string()),
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();

    let snap_72 = recent_72h.snapshot.expect("snapshot exists");
    let proj_72 = snap_72
        .projects
        .iter()
        .find(|p| p.project_key == "proj-main")
        .unwrap();
    let topic_72 = proj_72.topics.iter().find(|t| t.topic_id == "t1").unwrap();
    let node_ids_72: Vec<&str> = topic_72.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(!node_ids_72.contains(&"node#unex-100h"));
    assert!(node_ids_72.contains(&"node#comp-10h"));
    assert!(node_ids_72.contains(&"node#comp-36h"));
    assert!(!node_ids_72.contains(&"node#dismissed"));

    assert!(!recent_md_72h.contains("node#unex-100h"));
    assert!(recent_md_72h.contains("node#comp-10h"));
    assert!(recent_md_72h.contains("node#comp-36h"));
    assert!(!recent_md_72h.contains("node#dismissed"));

    assert!(snap_72
        .projects
        .iter()
        .any(|p| p.project_key == "proj-old-only"));
    assert!(recent_md_72h.contains("proj-old-only"));

    // Verify 5: all mode (returns all unablated nodes including 100h-old unexplored node)
    let (recent_all, recent_md_all) = service
        .query_recent_memory_markdown_and_snapshot_with_storage(
            MemoryRecentQueryParams {
                all: true,
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();

    let snap_all = recent_all.snapshot.expect("snapshot exists");
    let proj_all = snap_all
        .projects
        .iter()
        .find(|p| p.project_key == "proj-main")
        .unwrap();
    let topic_all = proj_all.topics.iter().find(|t| t.topic_id == "t1").unwrap();
    let node_ids_all: Vec<&str> = topic_all.nodes.iter().map(|n| n.id.as_str()).collect();
    assert!(node_ids_all.contains(&"node#unex-100h"));
    assert!(node_ids_all.contains(&"node#comp-10h"));
    assert!(node_ids_all.contains(&"node#comp-36h"));
    assert!(!node_ids_all.contains(&"node#dismissed"));

    assert!(recent_md_all.contains("node#unex-100h"));
    assert!(recent_md_all.contains("node#comp-10h"));
    assert!(recent_md_all.contains("node#comp-36h"));
    assert!(!recent_md_all.contains("node#dismissed"));

    assert!(snap_all
        .projects
        .iter()
        .any(|p| p.project_key == "proj-old-only"));
    assert!(recent_md_all.contains("proj-old-only"));

    // Verify disk files: recent/latest.md and .state/recent.json must NEVER exist
    assert!(storage.read_markdown("recent/latest.md").unwrap().is_none());
    assert!(!storage.state_recent_file().exists());

    std::fs::remove_dir_all(tmp).ok();
}

#[tokio::test]
async fn test_update_memory_node_status_explicit_and_scan() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-status-{}", Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let _tenant_id = "default";
    let storage = service.memory_storage();

    let mut proj = ProjectMemoryState::new("proj-target");
    let mut tree = TopicTree::new("topic-1", "Topic One");
    let mut node = make_test_node(
        "target#node-1",
        NodeStatus::Unexplored,
        Some("2026-11-04T00:00:00Z".to_string()),
        "Target node to update",
    );
    node.topic_id = "topic-1".to_string();
    tree.nodes.insert(node.id.clone(), node);
    proj.topic_trees.insert("topic-1".to_string(), tree);
    storage
        .write_project_state_atomic("proj-target", &proj)
        .unwrap();

    // 1. Update with explicit project_slug to Completed
    let updated = service
        .update_memory_node_status_in(
            "target#node-1",
            NodeStatus::Completed,
            Some("proj-target"),
            Some("48h"),
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(updated.status, NodeStatus::Completed);

    let proj_state = service
        .get_project_memory_state_in("proj-target", &storage)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        proj_state
            .topic_trees
            .get("topic-1")
            .unwrap()
            .nodes
            .get("target#node-1")
            .unwrap()
            .status,
        NodeStatus::Completed
    );

    // 2. Update with project_slug = None (auto-scan) to Dismissed
    let updated2 = service
        .update_memory_node_status_in(
            "target#node-1",
            NodeStatus::Dismissed,
            None,
            Some("48h"),
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(updated2.status, NodeStatus::Dismissed);

    // Markdown must have excluded the dismissed node
    let proj_md = storage
        .read_markdown("projects/proj-target.md")
        .unwrap()
        .unwrap();
    assert!(!proj_md.contains("target#node-1"));

    // Recent slice should be empty because only node was dismissed, and .state/recent.json must not be created
    assert!(!storage.state_recent_file().exists());
    let recent_view = service
        .query_recent_memory_snapshot_with_storage(
            crate::params::MemoryRecentQueryParams {
                all: true,
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(recent_view.status, crate::model::RecentMemoryStatus::Empty);

    // 3. Not found returns error
    let err = service
        .update_memory_node_status_in(
            "non-existent-node",
            NodeStatus::Completed,
            None,
            None,
            &storage,
        )
        .await;
    assert!(err.is_err());

    // 4. Update status to Continued must be rejected
    let err_cont = service
        .update_memory_node_status_in(
            "target#node-1",
            NodeStatus::Continued,
            Some("proj-target"),
            None,
            &storage,
        )
        .await;
    assert!(err_cont.is_err());
    let err_msg = err_cont.unwrap_err().to_string();
    assert!(err_msg.contains("continued"));

    std::fs::remove_dir_all(tmp).ok();
}

/// 便携路径锚点折叠前生成的历史 slug 状态，必须自动并入规范 slug 且不丢悬空分支。
#[tokio::test]
async fn test_legacy_unfolded_slug_state_merges_into_canonical_slug() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-legacy-slug-{}", Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();
    let service = AppService::open_with_db_path(db_path).await.unwrap();
    // 历史 slug 前缀在真实主机上由 home 目录推导；测试显式注入以便断言确定性。
    let storage = service
        .memory_storage()
        .with_legacy_slug_prefix(Some("users-fixture-user".to_string()));

    let canonical_slug = crate::model::slug::project_path_to_slug("~/code-space/demo-project");
    let legacy_slug = format!("users-fixture-user-{canonical_slug}");
    assert_eq!(canonical_slug, "code-space-demo-project");

    // 1. 旧未折叠 slug：含一个 unexplored 悬空分支与一条较高水位
    let mut legacy_state = crate::model::ProjectMemoryState::new(&legacy_slug);
    legacy_state.set_watermark("sess-legacy-1", 7);
    legacy_state.topic_trees.insert(
        "legacy-topic".to_string(),
        TopicTree {
            topic_id: "legacy-topic".to_string(),
            topic_name: "历史主题".to_string(),
            description: None,
            root_node_ids: vec!["11111111#T2".to_string()],
            nodes: std::collections::HashMap::from([(
                "11111111#T2".to_string(),
                MemoryTreeNode {
                    id: "11111111#T2".to_string(),
                    parent_id: None,
                    topic_id: "legacy-topic".to_string(),
                    summary: "历史遗留的待探索分支".to_string(),
                    status: NodeStatus::Unexplored,
                    source_session_id: "sess-legacy-1".to_string(),
                    turn_index: 2,
                    turn_started_at: Some("2026-10-05T09:00:00Z".to_string()),
                    kind: None,
                    context: None,
                    detail: None,
                    status_reason: None,
                    resolved_by_session_id: None,
                    todo: None,
                    created_at: "2026-10-05T09:00:00Z".to_string(),
                    updated_at: "2026-10-05T09:00:00Z".to_string(),
                },
            )]),
        },
    );
    storage
        .write_project_state_atomic(&legacy_slug, &legacy_state)
        .expect("write legacy state");

    // 2. 规范 slug 下追加一个新分支（走 AppService 提交路径）
    let payload = TopicEvolutionCommitPayload {
        project_slug: canonical_slug.clone(),
        topic_id: "canonical-topic".to_string(),
        topic_name: Some("规范主题".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: MemoryTreeNode {
            id: "22222222#T1".to_string(),
            parent_id: None,
            topic_id: "canonical-topic".to_string(),
            summary: "规范 slug 下的新结论".to_string(),
            status: NodeStatus::Completed,
            source_session_id: "sess-canonical-1".to_string(),
            turn_index: 1,
            turn_started_at: Some("2026-11-02T10:00:00Z".to_string()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: "2026-11-02T10:00:00Z".to_string(),
            updated_at: "2026-11-02T10:00:00Z".to_string(),
        },
        unexplored_siblings: Vec::new(),
    };
    service
        .commit_memory_topic_evolution_to(payload, &storage)
        .await
        .expect("commit new branch");

    // 3. 读取规范 slug 时历史主题、悬空分支与水位被无损合并
    let state = service
        .get_project_memory_state(&canonical_slug)
        .await
        .expect("read canonical state")
        .expect("canonical state exists");
    assert!(state.topic_trees.contains_key("canonical-topic"));
    let legacy_tree = state
        .topic_trees
        .get("legacy-topic")
        .expect("legacy topic merged");
    assert_eq!(
        legacy_tree.nodes.get("11111111#T2").map(|n| n.status),
        Some(NodeStatus::Unexplored),
        "历史悬空分支不得在合并中丢失"
    );
    assert_eq!(state.get_watermark("sess-legacy-1"), Some(7));

    // 4. 旧状态文件被收敛清理，Markdown 投影同时包含新旧分支
    assert!(!storage.state_project_file(&legacy_slug).exists());
    assert!(storage.state_project_file(&canonical_slug).exists());
    let markdown = storage
        .read_markdown(format!("projects/{canonical_slug}.md"))
        .expect("read project markdown")
        .expect("project markdown exists");
    assert!(markdown.contains("历史遗留的待探索分支"));
    assert!(markdown.contains("规范 slug 下的新结论"));

    std::fs::remove_dir_all(tmp).ok();
}

#[tokio::test]
async fn test_watermark_auto_sealing_and_reset_preserves_knowledge_tree() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-watermark-reset-{}", Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let pool = service.db.pool();
    let _tenant_id = "default";

    // 1. 准备测试适配器与数据源，并导入一个 3 轮会话
    let adapter = conversations::ConversationAdapter {
        id: "adapter-wm".to_string(),
        name: "WM Adapter".to_string(),
        kind: conversations::ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: conversations::ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![conversations::ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-10-21T10:00:00Z".to_string(),
        updated_at: "2026-10-21T10:00:00Z".to_string(),
    };
    let source = conversations::ConversationStream {
        id: "source-wm".to_string(),
        adapter_id: "adapter-wm".to_string(),
        name: "WM Source".to_string(),
        kind: conversations::ConversationSourceKind::Directory,
        location: "/fixture/path".to_string(),
        config_json: None,
        created_at: "2026-10-21T10:00:00Z".to_string(),
        updated_at: "2026-10-21T10:00:00Z".to_string(),
    };
    conversations::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .unwrap();
    conversations::upsert_conversation_stream_sqlx(pool, &source)
        .await
        .unwrap();

    let now_str = chrono::Utc::now().to_rfc3339();
    let session = conversations::NormalizedConversationSession {
        external_id: "s-wm-session-1".to_string(),
        title: Some("Session 1".to_string()),
        project_path: Some("/code/project-a".to_string()),
        started_at: Some(now_str.clone()),
        updated_at: Some(now_str.clone()),
        source_locator: None,
        source_fingerprint: None,
        turns: vec![
            conversations::NormalizedConversationTurn {
                external_id: Some("t0".to_string()),
                turn_index: 0,
                prompt: "Turn 0".to_string(),
                title: None,
                started_at: Some(now_str.clone()),
                ended_at: Some(now_str.clone()),
                model: None,
                parts: vec![],
                ..Default::default()
            },
            conversations::NormalizedConversationTurn {
                external_id: Some("t1".to_string()),
                turn_index: 1,
                prompt: "Turn 1".to_string(),
                title: None,
                started_at: Some(now_str.clone()),
                ended_at: Some(now_str.clone()),
                model: None,
                parts: vec![],
                ..Default::default()
            },
            conversations::NormalizedConversationTurn {
                external_id: Some("t2".to_string()),
                turn_index: 2,
                prompt: "Turn 2".to_string(),
                title: None,
                started_at: Some(now_str.clone()),
                ended_at: Some(now_str.clone()),
                model: None,
                parts: vec![],
                ..Default::default()
            },
        ],
        execution_origin: None,
        execution_purpose: None,
        user_visible: Some(true),
    };

    conversations::import_conversation_sessions_sqlx(pool, &source, &[session], false)
        .await
        .unwrap();

    let session_id = ::conversations::test_support::load_canonical_session_id_by_external_sqlx(
        pool,
        conversations::ConversationRecordKind::Session,
        "s-wm-session-1",
    )
    .await
    .unwrap();
    let short_id = asset_core::contracts::id_fragment::conversation_id_fragment(&session_id);

    // 初始状态：未处理列表应包含该会话（turn_count = 3, watermark = 0）
    let unprocessed = service
        .list_unprocessed_conversation_sessions(
            crate::recent::unprocessed_sessions::UnprocessedSessionScanParams {
                limit: 10,
                offset: 0,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(unprocessed.len(), 1);
    assert_eq!(unprocessed[0].session.id, session_id);

    // 2. Commit topic evolution 并指定 scanned_to_turn: Some(2)
    let payload = TopicEvolutionCommitPayload {
        project_slug: "project-a".to_string(),
        topic_id: "arch".to_string(),
        topic_name: Some("Architecture".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: MemoryTreeNode {
            id: format!("{short_id}#T1"),
            parent_id: None,
            topic_id: "arch".to_string(),
            summary: "Decide storage format".to_string(),
            status: NodeStatus::Completed,
            source_session_id: session_id.clone(),
            turn_index: 1,
            turn_started_at: Some(now_str.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: now_str.clone(),
            updated_at: now_str.clone(),
        },
        unexplored_siblings: Vec::new(),
    };
    service
        .commit_memory_topic_evolution_with_scanned_to_turn(payload, Some(2))
        .await
        .unwrap();

    // 水位应被封印至 2，因 turn_count 为 3 > 2，仍有 1 轮未处理
    assert_eq!(
        service
            .check_memory_session_watermark("project-a", &session_id)
            .await
            .unwrap(),
        Some(2)
    );
    let unprocessed_after_2 = service
        .list_unprocessed_conversation_sessions(
            crate::recent::unprocessed_sessions::UnprocessedSessionScanParams {
                limit: 10,
                offset: 0,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(unprocessed_after_2.len(), 1);

    // 3. Commit 时若未提供 scanned_to_turn，默认封印至 DB 最大 turn_count (3)
    let payload2 = TopicEvolutionCommitPayload {
        project_slug: "project-a".to_string(),
        topic_id: "arch".to_string(),
        topic_name: Some("Architecture".to_string()),
        topic_description: None,
        parent_node_id: Some(format!("{short_id}#T1")),
        parent_new_status: None,
        new_node: MemoryTreeNode {
            id: format!("{short_id}#T2"),
            parent_id: Some(format!("{short_id}#T1")),
            topic_id: "arch".to_string(),
            summary: "Implement ledger".to_string(),
            status: NodeStatus::Completed,
            source_session_id: session_id.clone(),
            turn_index: 2,
            turn_started_at: Some(now_str.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: now_str.clone(),
            updated_at: now_str.clone(),
        },
        unexplored_siblings: Vec::new(),
    };
    service
        .commit_memory_topic_evolution_with_scanned_to_turn(payload2, None)
        .await
        .unwrap();

    // 水位应自动封印至 3 (DB turn_count)
    assert_eq!(
        service
            .check_memory_session_watermark("project-a", &session_id)
            .await
            .unwrap(),
        Some(3)
    );
    // 未处理队列中不再包含此会话
    let unprocessed_empty = service
        .list_unprocessed_conversation_sessions(
            crate::recent::unprocessed_sessions::UnprocessedSessionScanParams {
                limit: 10,
                offset: 0,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(unprocessed_empty.is_empty());

    // 4. 重置 project-a 的水位：
    // watermarks.json 中该项目的水位被清除，会话重新进入未处理队列
    // 但 .state/projects/project-a.json 中的知识树与节点完好无损！
    service
        .reset_memory_watermarks(Some("project-a"))
        .await
        .unwrap();

    assert_eq!(
        service
            .check_memory_session_watermark("project-a", &session_id)
            .await
            .unwrap(),
        None
    );

    // 会话重新进入未处理队列
    let unprocessed_reentered = service
        .list_unprocessed_conversation_sessions(
            crate::recent::unprocessed_sessions::UnprocessedSessionScanParams {
                limit: 10,
                offset: 0,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(unprocessed_reentered.len(), 1);
    assert_eq!(unprocessed_reentered[0].session.id, session_id);

    // 验证 .state/projects/project-a.json 知识树完好无损
    let proj_state = service
        .get_project_memory_state("project-a")
        .await
        .unwrap()
        .expect("project state exists");
    assert!(proj_state.topic_trees.contains_key("arch"));
    let arch_tree = proj_state.topic_trees.get("arch").unwrap();
    assert_eq!(arch_tree.nodes.len(), 2);
    assert!(arch_tree.nodes.contains_key(&format!("{short_id}#T1")));
    assert!(arch_tree.nodes.contains_key(&format!("{short_id}#T2")));

    std::fs::remove_dir_all(tmp).ok();
}
