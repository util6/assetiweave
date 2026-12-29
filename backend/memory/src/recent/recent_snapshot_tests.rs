use super::*;
use crate::recent::{
    RecentConversationSession, RecentConversationSessionListParams, RecentConversationView,
};
use crate::test_support::AppService;
use asset_core::contracts::AppError;
use chrono::Utc;
use conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationPartKind, ConversationPartRole, ConversationSourceKind, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use std::fs;
use uuid::Uuid;

struct TestHarness {
    tmp_dir: std::path::PathBuf,
    db_path: std::path::PathBuf,
    mem_dir: std::path::PathBuf,
}

impl TestHarness {
    fn new(prefix: &str) -> Self {
        let tmp =
            std::env::temp_dir().join(format!("aiw-snapshot-test-{prefix}-{}", Uuid::new_v4()));
        let db_dir = tmp.join("db");
        // 记忆根目录由运行时锚定在数据库同级目录，测试不再写全局环境变量。
        let mem_dir = db_dir.join("memories");
        fs::create_dir_all(&db_dir).unwrap();
        fs::create_dir_all(&mem_dir).unwrap();
        let db_path = db_dir.join("app.db");
        Self {
            tmp_dir: tmp,
            db_path,
            mem_dir,
        }
    }

    async fn create_service(&self) -> AppService {
        AppService::open_with_db_path(self.db_path.clone())
            .await
            .unwrap()
    }

    fn state_recent_file(&self, _tenant_id: &str) -> std::path::PathBuf {
        let path = self.mem_dir.join(".state").join("recent.json");
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        path
    }
    fn storage(&self, _tenant_id: &str) -> crate::storage::storage::MemoryStorage {
        crate::storage::storage::MemoryStorage::new_with_root(self.mem_dir.clone())
    }
}

impl Drop for TestHarness {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.tmp_dir).ok();
    }
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_missing_file() {
    let harness = TestHarness::new("missing");
    let service = harness.create_service().await;
    let storage = harness.storage("default");

    let res = service
        .get_recent_memory_snapshot_with_storage(&storage)
        .await
        .unwrap();
    assert_eq!(res.status, RecentMemoryStatus::Empty);
    assert!(res.snapshot.is_none());
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_empty_file() {
    let harness = TestHarness::new("empty");
    let service = harness.create_service().await;
    let path = harness.state_recent_file("default");
    let storage = harness.storage("default");

    fs::write(&path, "   \n\t  ").unwrap();

    let res = service
        .get_recent_memory_snapshot_with_storage(&storage)
        .await
        .unwrap();
    assert_eq!(res.status, RecentMemoryStatus::Empty);
    assert!(res.snapshot.is_none());
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_malformed_json() {
    let harness = TestHarness::new("malformed");
    let service = harness.create_service().await;
    let path = harness.state_recent_file("default");
    let storage = harness.storage("default");

    fs::write(&path, "{\"invalid\": [not json").unwrap();

    let res = service
        .get_recent_memory_snapshot_with_storage(&storage)
        .await
        .unwrap();
    assert_eq!(res.status, RecentMemoryStatus::Empty);
    assert!(res.snapshot.is_none());
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_valid_json_recent_state_file() {
    let state_file_json = r#"{
        "schema_version": 1,
        "updated_at": "2026-11-02T12:00:00Z",
        "projects": [
            {
                "project_key": "assetiweave-core",
                "project_path": "/Users/test/assetiweave",
                "updated_at": "2026-11-02T12:00:00Z",
                "topics": [
                    {
                        "topic_id": "migration-164",
                        "topic": "Memory Subsystem Refactor",
                        "updated_at": "2026-11-02T12:00:00Z",
                        "nodes": [
                            {
                                "id": "098b0c4b#T13",
                                "parent_id": null,
                                "status": "completed",
                                "label": "Implement .state/ schema",
                                "summary": "Direct JSON DTO storage",
                                "recorded_at": "2026-11-02T11:00:00Z"
                            },
                            {
                                "id": "098b0c4b#T14",
                                "parent_id": "098b0c4b#T13",
                                "status": "continued",
                                "label": "Tree UI visualization",
                                "summary": "Multi-way tree rendering",
                                "recorded_at": "2026-11-02T11:30:00Z"
                            },
                            {
                                "id": "098b0c4b#T14.1",
                                "parent_id": "098b0c4b#T13",
                                "status": "unexplored",
                                "label": "Explore SQLite cache",
                                "summary": "Investigate fast SQLite query cache",
                                "recorded_at": "2026-11-02T11:45:00Z"
                            }
                        ]
                    }
                ]
            }
        ]
    }"#;

    let state_file: RecentStateFile = serde_json::from_str(state_file_json).unwrap();
    let res = convert_recent_state_file_to_view(state_file);
    assert_eq!(res.status, RecentMemoryStatus::Ready);

    let snapshot = res.snapshot.expect("snapshot must be present");
    assert_eq!(snapshot.projects.len(), 1);

    let proj = &snapshot.projects[0];
    assert_eq!(proj.project_key, "assetiweave-core");
    assert_eq!(proj.project_title, "/Users/test/assetiweave");
    assert_eq!(proj.topics.len(), 1);

    let topic = &proj.topics[0];
    assert_eq!(topic.topic_id, "migration-164");
    assert_eq!(topic.topic, "Memory Subsystem Refactor");
    assert_eq!(topic.nodes.len(), 3);

    // Verify nodes
    assert_eq!(topic.nodes[0].id, "098b0c4b#T13");
    assert_eq!(topic.nodes[0].status, RecentNodeStatus::Completed);
    assert_eq!(topic.nodes[1].id, "098b0c4b#T14");
    assert_eq!(topic.nodes[1].parent_id, Some("098b0c4b#T13".to_string()));
    assert_eq!(topic.nodes[1].status, RecentNodeStatus::Continued);
    assert_eq!(topic.nodes[2].id, "098b0c4b#T14.1");
    assert_eq!(topic.nodes[2].status, RecentNodeStatus::Unexplored);

    // Verify backward-compatible items fallback
    assert_eq!(proj.items.len(), 3);
    assert_eq!(proj.items[0].item_id, "assetiweave-core-1");
    assert_eq!(proj.items[0].status, "completed");
    assert_eq!(proj.items[1].status, "continued");
    assert_eq!(proj.items[2].status, "unexplored");
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_trailing_comma() {
    let harness = TestHarness::new("trailing-comma");
    let service = harness.create_service().await;
    let path = harness.state_recent_file("default");
    let storage = harness.storage("default");

    fs::write(&path, r#"{"schema_version": 1, "projects": [],}"#).unwrap();

    let res = service
        .get_recent_memory_snapshot_with_storage(&storage)
        .await
        .unwrap();
    assert_eq!(res.status, RecentMemoryStatus::Empty);
    assert!(res.snapshot.is_none());
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_truncated_braces() {
    let harness = TestHarness::new("truncated-braces");
    let service = harness.create_service().await;
    let path = harness.state_recent_file("default");
    let storage = harness.storage("default");

    fs::write(
        &path,
        r#"{"schema_version": 1, "projects": [{"project_key": "core""#,
    )
    .unwrap();

    let res = service
        .get_recent_memory_snapshot_with_storage(&storage)
        .await
        .unwrap();
    assert_eq!(res.status, RecentMemoryStatus::Empty);
    assert!(res.snapshot.is_none());
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_non_utf8_bytes() {
    let harness = TestHarness::new("non-utf8");
    let service = harness.create_service().await;
    let path = harness.state_recent_file("default");
    let storage = harness.storage("default");

    // Write raw invalid UTF-8 byte sequence
    let invalid_bytes = [0xFF, 0xFE, 0xFD, 0x80, 0x81, 0xC0, 0xAF];
    fs::write(&path, invalid_bytes).unwrap();

    let res = service
        .get_recent_memory_snapshot_with_storage(&storage)
        .await
        .unwrap();
    assert_eq!(res.status, RecentMemoryStatus::Empty);
    assert!(res.snapshot.is_none());
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_circular_references() {
    let state_file_json = r#"{
        "schema_version": 1,
        "updated_at": "2026-11-02T12:00:00Z",
        "projects": [
            {
                "project_key": "assetiweave-circular",
                "project_path": "/Users/test/circular",
                "updated_at": "2026-11-02T12:00:00Z",
                "topics": [
                    {
                        "topic_id": "topic-cycle",
                        "topic": "Cycle Topic",
                        "updated_at": "2026-11-02T12:00:00Z",
                        "nodes": [
                            {
                                "id": "node-A#T1",
                                "parent_id": "node-B#T2",
                                "status": "continued",
                                "label": "Node A",
                                "summary": "Points to B",
                                "recorded_at": "2026-11-02T11:00:00Z"
                            },
                            {
                                "id": "node-B#T2",
                                "parent_id": "node-A#T1",
                                "status": "continued",
                                "label": "Node B",
                                "summary": "Points to A",
                                "recorded_at": "2026-11-02T11:30:00Z"
                            }
                        ]
                    }
                ]
            }
        ]
    }"#;

    let state_file: RecentStateFile = serde_json::from_str(state_file_json).unwrap();
    let res = convert_recent_state_file_to_view(state_file);
    assert_eq!(res.status, RecentMemoryStatus::Ready);
    let snapshot = res.snapshot.unwrap();
    assert_eq!(snapshot.projects.len(), 1);
    assert_eq!(snapshot.projects[0].topics[0].nodes.len(), 2);
    assert_eq!(snapshot.projects[0].items.len(), 2);
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_deep_tree_hierarchy() {
    // Generate a 12-level deep hierarchy chain with branching siblings
    let mut nodes = Vec::new();
    let mut parent_id: Option<String> = None;
    for depth in 0..12 {
        let node_id = format!("sess-{depth:02}#T{depth}");
        nodes.push(RecentTreeNodeView {
            id: node_id.clone(),
            parent_id: parent_id.clone(),
            status: if depth % 3 == 0 {
                RecentNodeStatus::Completed
            } else if depth % 3 == 1 {
                RecentNodeStatus::Continued
            } else {
                RecentNodeStatus::Unexplored
            },
            label: format!("Deep Level {depth}"),
            summary: format!("Summary for depth {depth} under parent {parent_id:?}"),
            recorded_at: Some("2026-11-02T10:00:00Z".to_string()),
            source_session_id: None,
            turn_index: None,
            session_title: None,
            source_agent: None,
            session_available: None,
            parent_summary: None,
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
        });

        // Add sibling branch
        if depth > 0 && depth % 2 == 0 {
            nodes.push(RecentTreeNodeView {
                id: format!("sess-{depth:02}#T{depth}.sibling"),
                parent_id: parent_id.clone(),
                status: RecentNodeStatus::Unexplored,
                label: format!("Sibling Level {depth}"),
                summary: format!("Sibling summary for depth {depth}"),
                recorded_at: Some("2026-11-02T10:15:00Z".to_string()),
                source_session_id: None,
                turn_index: None,
                session_title: None,
                source_agent: None,
                session_available: None,
                parent_summary: None,
                kind: None,
                context: None,
                detail: None,
                status_reason: None,
                resolved_by_session_id: None,
                todo: None,
            });
        }

        parent_id = Some(node_id);
    }

    let state_file = RecentStateFile {
        schema_version: 1,
        updated_at: "2026-11-02T12:00:00Z".to_string(),
        projects: vec![RecentStateProject {
            project_key: "deep-project".to_string(),
            project_path: Some("/Users/test/deep".to_string()),
            updated_at: "2026-11-02T12:00:00Z".to_string(),
            topics: vec![RecentTopicView {
                topic_id: "deep-topic".to_string(),
                topic: "Deep Tree Hierarchy Topic".to_string(),
                description: None,
                updated_at: "2026-11-02T12:00:00Z".to_string(),
                nodes,
            }],
        }],
    };

    let res = convert_recent_state_file_to_view(state_file);
    assert_eq!(res.status, RecentMemoryStatus::Ready);
    let snapshot = res.snapshot.unwrap();
    let topic = &snapshot.projects[0].topics[0];
    assert_eq!(topic.nodes.len(), 17); // 12 mainline + 5 siblings
    assert_eq!(snapshot.projects[0].items.len(), 17);
    assert_eq!(snapshot.projects[0].source_session_count, 12);
}

#[tokio::test]
async fn test_get_recent_memory_snapshot_enriches_sqlite_parent_summary_and_turn_started_at() {
    use crate::model::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};

    let harness = TestHarness::new("enrich");
    let service = harness.create_service().await;
    let storage = harness.storage("default");

    // Insert a conversation source + session into SQLite
    sqlx::query(
        "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, created_at, updated_at) \
         VALUES ('src-1', 'claude-code', 'Claude Code', 'local', '/tmp', '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z')",
    )
    .execute(service.db.pool())
    .await
    .unwrap();

    let full_sess_id =
        "conversation-session-098b0c4b11223344556677889900aabbccddeeff001122334455667788990011";
    ::conversations::test_support::seed_three_tier_session_sqlx(
        service.db.pool(),
        &::conversations::test_support::SeedSessionRow {
            kind: conversations::ConversationRecordKind::Session,
            id_hint: full_sess_id,
            source_id: "src-1",
            adapter_id: "claude-code",
            external_id: "ext-1",
            title: "Refactor Recent UI",
            project_path: Some("/Users/test/assetiweave"),
            last_cwd: Some("/Users/test/assetiweave"),
            created_at: "2026-11-01T00:00:00Z",
            imported_at: "2026-11-01T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();

    // Write full project state (with a Continued parent node and a Dismissed node)
    let mut full_tree = TopicTree::new("ui-rewrite", "UI 重写");
    full_tree.insert_node(
        MemoryTreeNode {
            id: "098b0c4b#T1".to_string(),
            parent_id: None,
            topic_id: "ui-rewrite".to_string(),
            summary: "旧版前端与 .state 结构脱节".to_string(),
            status: NodeStatus::Continued,
            source_session_id: full_sess_id.to_string(),
            turn_index: 1,
            turn_started_at: Some("2026-11-01T08:00:00Z".to_string()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: "2026-11-05T00:00:00Z".to_string(),
            updated_at: "2026-11-05T00:00:00Z".to_string(),
        },
        true,
    );
    full_tree.insert_node(
        MemoryTreeNode {
            id: "098b0c4b#T2".to_string(),
            parent_id: Some("098b0c4b#T1".to_string()),
            topic_id: "ui-rewrite".to_string(),
            summary: "按 .state JSON 重写前端工作区".to_string(),
            status: NodeStatus::Unexplored,
            source_session_id: full_sess_id.to_string(),
            turn_index: 2,
            turn_started_at: Some("2026-11-02T09:30:00Z".to_string()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: "2026-11-05T00:00:00Z".to_string(),
            updated_at: "2026-11-05T00:00:00Z".to_string(),
        },
        false,
    );
    full_tree.insert_node(
        MemoryTreeNode {
            id: "098b0c4b#T3".to_string(),
            parent_id: None,
            topic_id: "ui-rewrite".to_string(),
            summary: "被废弃的旧方案".to_string(),
            status: NodeStatus::Dismissed,
            source_session_id: full_sess_id.to_string(),
            turn_index: 3,
            turn_started_at: Some("2026-11-02T10:00:00Z".to_string()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: "2026-11-05T00:00:00Z".to_string(),
            updated_at: "2026-11-05T00:00:00Z".to_string(),
        },
        true,
    );

    let mut full_proj = ProjectMemoryState::new("users-test-assetiweave");
    full_proj
        .topic_trees
        .insert("ui-rewrite".to_string(), full_tree);
    full_proj
        .session_watermarks
        .insert(full_sess_id.to_string(), 3);
    storage
        .write_project_state_atomic("users-test-assetiweave", &full_proj)
        .unwrap();

    // Query purely from .state/projects/*.json without any .state/recent.json
    // Window [09:00, 09:45] includes child (09:30) but excludes parent (08:00) and dismissed (10:00)
    assert!(!storage.state_recent_file().exists());
    let view = service
        .query_recent_memory_snapshot_with_storage(
            MemoryRecentQueryParams {
                window: None,
                since: Some("2026-11-02T09:00:00Z".to_string()),
                until: Some("2026-11-02T09:45:00Z".to_string()),
                all: false,
            },
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(view.status, RecentMemoryStatus::Ready);
    let snap = view.snapshot.unwrap();
    assert_eq!(snap.projects.len(), 1);

    let proj = &snap.projects[0];
    assert_eq!(proj.project_title, "assetiweave");
    assert_eq!(
        proj.project_path.as_deref(),
        Some("/Users/test/assetiweave")
    );

    let node = &proj.topics[0].nodes[0];
    assert_eq!(node.recorded_at.as_deref(), Some("2026-11-02T09:30:00Z"));
    assert_eq!(node.source_session_id.as_deref(), Some(full_sess_id));
    assert_eq!(node.session_title.as_deref(), Some("Refactor Recent UI"));
    assert_eq!(node.source_agent.as_deref(), Some("claude-code"));
    assert_eq!(node.session_available, Some(true));
    assert_eq!(
        node.parent_summary.as_deref(),
        Some("旧版前端与 .state 结构脱节")
    );

    // Full project state view should include Continued parent and exclude Dismissed
    let full_view = service
        .get_memory_project_state_view_with_storage("users-test-assetiweave", &storage)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(full_view.project_title, "assetiweave");
    assert_eq!(full_view.watermark_count, 1);
    assert_eq!(full_view.topics[0].nodes.len(), 2);
}

#[tokio::test]
async fn test_pure_time_range_slicing_does_not_leak_old_unexplored_or_parent_timestamp() {
    use crate::model::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};

    let harness = TestHarness::new("pure-slice");
    let service = harness.create_service().await;
    let storage = harness.storage("default");

    let now = chrono::Utc::now();
    let ten_days_ago = (now - chrono::Duration::days(10)).to_rfc3339();
    let five_days_ago = (now - chrono::Duration::days(5)).to_rfc3339();
    let two_hours_ago = (now - chrono::Duration::hours(2)).to_rfc3339();

    let mut tree = TopicTree::new("topic-1", "Pure Slice");
    // 1. Old unexplored node from 10 days ago (should NOT leak into 48h window)
    tree.insert_node(
        MemoryTreeNode {
            id: "old001#T1.1".to_string(),
            parent_id: None,
            topic_id: "topic-1".to_string(),
            summary: "10-day-old hanging unexplored branch".to_string(),
            status: NodeStatus::Unexplored,
            source_session_id: "sess-old-1".to_string(),
            turn_index: 1,
            turn_started_at: Some(ten_days_ago.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: ten_days_ago.clone(),
            updated_at: ten_days_ago.clone(),
        },
        true,
    );

    // 2. Old unexplored parent from 10 days ago, inherited by today's child
    tree.insert_node(
        MemoryTreeNode {
            id: "old002#T1.1".to_string(),
            parent_id: None,
            topic_id: "topic-1".to_string(),
            summary: "10-day-old parent branch".to_string(),
            status: NodeStatus::Unexplored,
            source_session_id: "sess-old-2".to_string(),
            turn_index: 1,
            turn_started_at: Some(ten_days_ago.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: ten_days_ago.clone(),
            updated_at: ten_days_ago,
        },
        true,
    );
    tree.insert_node(
        MemoryTreeNode {
            id: "new003#T1".to_string(),
            parent_id: Some("old002#T1.1".to_string()),
            topic_id: "topic-1".to_string(),
            summary: "Today's child continuing 10-day-old parent".to_string(),
            status: NodeStatus::Completed,
            source_session_id: "sess-new-3".to_string(),
            turn_index: 1,
            turn_started_at: Some(two_hours_ago.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: two_hours_ago.clone(),
            updated_at: two_hours_ago,
        },
        false,
    );

    // 3. 5-day-old completed node (outside 48h, inside 7d)
    tree.insert_node(
        MemoryTreeNode {
            id: "mid004#T1".to_string(),
            parent_id: None,
            topic_id: "topic-1".to_string(),
            summary: "5-day-old completed milestone".to_string(),
            status: NodeStatus::Completed,
            source_session_id: "sess-mid-4".to_string(),
            turn_index: 1,
            turn_started_at: Some(five_days_ago.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: five_days_ago.clone(),
            updated_at: five_days_ago,
        },
        true,
    );

    let mut proj = ProjectMemoryState::new("slice-proj");
    proj.topic_trees.insert("topic-1".to_string(), tree);
    storage
        .write_project_state_atomic("slice-proj", &proj)
        .unwrap();

    // Verify 48h: ONLY today's node is returned, with parent_summary from 10-day-old parent
    let view_48h = service
        .query_recent_memory_snapshot_with_storage(
            MemoryRecentQueryParams {
                window: Some("48h".to_string()),
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(view_48h.status, RecentMemoryStatus::Ready);
    let nodes_48h = &view_48h.snapshot.unwrap().projects[0].topics[0].nodes;
    assert_eq!(nodes_48h.len(), 1);
    assert_eq!(nodes_48h[0].id, "new003#T1");
    assert_eq!(
        nodes_48h[0].parent_summary.as_deref(),
        Some("10-day-old parent branch")
    );

    // Verify 7d: today's node + 5-day-old node, still NO 10-day-old nodes
    let view_7d = service
        .query_recent_memory_snapshot_with_storage(
            MemoryRecentQueryParams {
                window: Some("7d".to_string()),
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    let snap_7d = view_7d.snapshot.unwrap();
    let ids_7d: Vec<&str> = snap_7d.projects[0].topics[0]
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(ids_7d.len(), 2);
    assert!(ids_7d.contains(&"new003#T1"));
    assert!(ids_7d.contains(&"mid004#T1"));

    // Verify all: returns old001#T1.1 (unablated), mid004#T1, new003#T1; old002#T1.1 is ablated!
    let view_all = service
        .query_recent_memory_snapshot_with_storage(
            MemoryRecentQueryParams {
                all: true,
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    let snap_all = view_all.snapshot.unwrap();
    let ids_all: Vec<&str> = snap_all.projects[0].topics[0]
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .collect();
    assert_eq!(ids_all.len(), 3);
    assert!(ids_all.contains(&"old001#T1.1"));
    assert!(ids_all.contains(&"mid004#T1"));
    assert!(ids_all.contains(&"new003#T1"));
    assert!(!ids_all.contains(&"old002#T1.1"));
}

#[tokio::test]
async fn test_last_sync_receipt_attached_and_reflects_manual_status_update() {
    use crate::model::{MemoryTreeNode, NodeStatus, TopicEvolutionCommitPayload};

    let harness = TestHarness::new("last-sync-update");
    let service = harness.create_service().await;
    let storage = harness.storage("default");

    let now = chrono::Utc::now().to_rfc3339();
    let payload = TopicEvolutionCommitPayload {
        project_slug: "sync-proj".to_string(),
        topic_id: "t1".to_string(),
        topic_name: Some("Sync Topic".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: MemoryTreeNode {
            id: "sync01#T1".to_string(),
            parent_id: None,
            topic_id: "t1".to_string(),
            summary: "Initial explored node".to_string(),
            status: NodeStatus::Unexplored,
            source_session_id: "sess-sync-1".to_string(),
            turn_index: 1,
            turn_started_at: Some(now.clone()),
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: now.clone(),
            updated_at: now,
        },
        unexplored_siblings: vec![],
    };

    service
        .commit_memory_topic_evolution_to(payload, &storage)
        .await
        .unwrap();

    // Must not create .state/recent.json or recent/latest.md
    assert!(!storage.state_recent_file().exists());
    assert!(storage.read_markdown("recent/latest.md").unwrap().is_none());

    // Update node status manually to completed
    service
        .update_memory_node_status_in(
            "sync01#T1",
            NodeStatus::Completed,
            Some("sync-proj"),
            None,
            &storage,
        )
        .await
        .unwrap();

    // Query immediately reflects completed status AND includes last_sync receipt
    let view = service
        .query_recent_memory_snapshot_with_storage(
            MemoryRecentQueryParams {
                window: Some("24h".to_string()),
                ..Default::default()
            },
            &storage,
        )
        .await
        .unwrap();
    assert_eq!(view.status, RecentMemoryStatus::Ready);
    let receipt = view.last_sync.expect("last_sync receipt must be attached");
    assert_eq!(receipt.nodes.len(), 1);
    assert_eq!(receipt.nodes[0].node_id, "sync01#T1");
    assert_eq!(
        view.snapshot.unwrap().projects[0].topics[0].nodes[0].status,
        RecentNodeStatus::Completed
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn recent_conversation_sessions_use_last_activity_and_resolve_project_directories() {
    use chrono::Duration as ChronoDuration;
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!(
        "assetiweave-recent-conversation-sessions-{}",
        Uuid::new_v4()
    ));
    let registered_root = root.join("registered-project");
    let registered_worktree = registered_root.join("worktree");
    let git_root = root.join("git-project");
    let git_alias = root.join("git-project-alias");
    let other_worktree = root.join("other-worktree");
    let plain_directory = root.join("plain-directory");
    for path in [
        registered_worktree.join("src"),
        git_root.join("packages/app"),
        other_worktree.join("src"),
        plain_directory.join("nested"),
    ] {
        fs::create_dir_all(path).expect("create recent conversation fixture directory");
    }
    fs::write(
        registered_worktree.join(".git"),
        "gitdir: ../.git/worktree\n",
    )
    .expect("create registered worktree marker");
    fs::create_dir_all(git_root.join(".git")).expect("create git root marker");
    fs::create_dir_all(other_worktree.join(".git")).expect("create other worktree marker");
    symlink(&git_root, &git_alias).expect("create project symlink");

    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open application service");
    let now = chrono::DateTime::parse_from_rfc3339("2026-08-31T12:00:00Z")
        .expect("parse fixture clock")
        .with_timezone(&Utc);
    let expected_registered_root = registered_root
        .canonicalize()
        .expect("canonicalize registered project root")
        .to_string_lossy()
        .to_string();
    let expected_git_root = git_root
        .canonicalize()
        .expect("canonicalize git project root")
        .to_string_lossy()
        .to_string();
    let expected_other_worktree = other_worktree
        .canonicalize()
        .expect("canonicalize other worktree root")
        .to_string_lossy()
        .to_string();
    let expected_plain_directory = plain_directory
        .join("nested")
        .canonicalize()
        .expect("canonicalize plain directory")
        .to_string_lossy()
        .to_string();
    let now_text = now.to_rfc3339();
    let adapter = ConversationAdapter {
        id: "recent-fixture-adapter".to_string(),
        name: "Fixture Agent".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now_text.clone(),
        updated_at: now_text.clone(),
    };
    let conversation_source = ConversationStream {
        id: "recent-fixture-source".to_string(),
        adapter_id: adapter.id.clone(),
        name: "Fixture Conversation Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now_text.clone(),
        updated_at: now_text,
    };
    let registered_root_text = registered_root.to_string_lossy().to_string();
    let registered_source_now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, repo_root, scan_subpath, enabled, priority, created_at, updated_at) VALUES (?1, ?2, 'local_folder', ?3, ?3, '', 1, 0, ?4, ?4)",
    )
    .bind("recent-registered-project")
    .bind("Registered Project")
    .bind(&registered_root_text)
    .bind(&registered_source_now)
    .execute(service.db.pool())
    .await
    .expect("seed registered project source");

    let fixture_session = |external_id: &str,
                           title: &str,
                           started_at: chrono::DateTime<Utc>,
                           updated_at: chrono::DateTime<Utc>,
                           cwd: Option<&Path>|
     -> NormalizedConversationSession {
        NormalizedConversationSession {
            external_id: external_id.to_string(),
            title: Some(title.to_string()),
            project_path: None,
            started_at: Some(started_at.to_rfc3339()),
            updated_at: Some(updated_at.to_rfc3339()),
            source_locator: Some(format!("fixture://{external_id}")),
            source_fingerprint: Some(format!("fingerprint-{external_id}")),
            turns: vec![NormalizedConversationTurn {
                external_id: Some(format!("turn-{external_id}")),
                turn_index: 0,
                prompt: title.to_string(),
                title: None,
                started_at: Some(updated_at.to_rfc3339()),
                ended_at: Some(updated_at.to_rfc3339()),
                model: None,
                parts: vec![NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("fixture answer".to_string()),
                    language: None,
                    command: None,
                    cwd: cwd.map(|path| path.to_string_lossy().to_string()),
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                }],
                ..Default::default()
            }],
            ..Default::default()
        }
    };
    let mut internal_agent_session = fixture_session(
        "internal-agent-execution",
        "Internal Agent execution payload",
        now - ChronoDuration::minutes(20),
        now - ChronoDuration::minutes(10),
        Some(&root.join("agent-executions/execution-fixture")),
    );
    internal_agent_session.project_path = Some(
        root.join("agent-executions/execution-fixture")
            .to_string_lossy()
            .to_string(),
    );
    let sessions = vec![
        internal_agent_session,
        fixture_session(
            "old-but-active",
            "Old but active",
            now - ChronoDuration::days(5),
            now - ChronoDuration::hours(24),
            Some(&registered_worktree.join("src")),
        ),
        fixture_session(
            "recently-imported-old",
            "Recently imported old session",
            now - ChronoDuration::days(10),
            now - ChronoDuration::days(10),
            Some(&other_worktree.join("src")),
        ),
        fixture_session(
            "registered-project",
            "Registered project session",
            now - ChronoDuration::hours(5),
            now - ChronoDuration::hours(2),
            Some(&registered_worktree.join("src")),
        ),
        fixture_session(
            "git-project",
            "Git project session",
            now - ChronoDuration::hours(4),
            now - ChronoDuration::hours(3),
            Some(&git_root.join("packages/app")),
        ),
        fixture_session(
            "git-project-through-symlink",
            "Git project symlink session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::hours(1),
            Some(&git_alias.join("packages/app")),
        ),
        fixture_session(
            "other-worktree",
            "Other worktree session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::minutes(30),
            Some(&other_worktree.join("src")),
        ),
        fixture_session(
            "without-cwd",
            "Without cwd",
            now - ChronoDuration::hours(2),
            now - ChronoDuration::hours(1),
            None,
        ),
        fixture_session(
            "plain-directory",
            "Plain directory session",
            now - ChronoDuration::hours(5),
            now - ChronoDuration::hours(4),
            Some(&plain_directory.join("nested")),
        ),
        fixture_session(
            "unix-seconds",
            "Unix seconds session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::minutes(90),
            Some(&registered_worktree.join("src")),
        ),
        fixture_session(
            "unix-milliseconds",
            "Unix milliseconds session",
            now - ChronoDuration::hours(3),
            now - ChronoDuration::minutes(100),
            Some(&registered_worktree.join("src")),
        ),
    ];
    let unix_seconds = (now - ChronoDuration::minutes(90)).timestamp();
    let unix_milliseconds = (now - ChronoDuration::minutes(100)).timestamp_millis();
    let pool = service.db.pool();
    let _tenant_id = "default";
    conversations::upsert_conversation_adapter_sqlx(pool, &adapter)
        .await
        .expect("upsert adapter");
    conversations::upsert_conversation_stream_sqlx(pool, &conversation_source)
        .await
        .expect("upsert source");
    conversations::import_conversation_sessions_sqlx(pool, &conversation_source, &sessions, false)
        .await
        .expect("import sessions");
    sqlx::query(
        "UPDATE conversation_sessions SET updated_at = ?1 WHERE external_id = 'unix-seconds'",
    )
    .bind(unix_seconds)
    .execute(pool)
    .await
    .map_err(AppError::Db)
    .expect("update unix-seconds");
    sqlx::query(
        "UPDATE conversation_sessions SET updated_at = ?1 WHERE external_id = 'unix-milliseconds'",
    )
    .bind(unix_milliseconds)
    .execute(pool)
    .await
    .map_err(AppError::Db)
    .expect("update unix-milliseconds");

    let project_view = service
        .list_recent_conversation_sessions_at(
            RecentConversationSessionListParams {
                view: RecentConversationView::Project,
                window_hours: None,
                limit: Some(50),
                offset: Some(0),
            },
            now,
        )
        .await
        .expect("list recent sessions by project");
    let time_view = service
        .list_recent_conversation_sessions_at(
            RecentConversationSessionListParams {
                view: RecentConversationView::Time,
                window_hours: None,
                limit: Some(50),
                offset: Some(0),
            },
            now,
        )
        .await
        .expect("list recent sessions by time");

    let project_ids = project_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    let time_ids = time_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(project_ids, time_ids);
    assert!(!project_ids.contains("recently-imported-old"));
    assert!(project_ids.contains("old-but-active"));
    assert!(project_ids.contains("unix-seconds"));
    assert!(project_ids.contains("unix-milliseconds"));
    assert!(!project_ids.contains("internal-agent-execution"));

    fn by_id<'a>(
        items: &'a [RecentConversationSession],
        id: &str,
    ) -> &'a RecentConversationSession {
        items
            .iter()
            .find(|item| item.session.external_id == id)
            .expect("recent session fixture is present")
    }
    assert_eq!(
        by_id(&project_view, "old-but-active")
            .project_path
            .as_deref(),
        Some(expected_registered_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "registered-project")
            .project_path
            .as_deref(),
        Some(expected_registered_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "git-project").project_path.as_deref(),
        Some(expected_git_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "git-project-through-symlink")
            .project_path
            .as_deref(),
        Some(expected_git_root.as_str())
    );
    assert_eq!(
        by_id(&project_view, "other-worktree")
            .project_path
            .as_deref(),
        Some(expected_other_worktree.as_str())
    );
    assert_eq!(
        by_id(&project_view, "plain-directory")
            .project_path
            .as_deref(),
        Some(expected_plain_directory.as_str())
    );
    assert_eq!(by_id(&project_view, "without-cwd").project_path, None);
    assert_eq!(
        by_id(&project_view, "old-but-active").source_agent,
        "Fixture Agent"
    );
    assert!(!project_ids.contains("other-tenant-session"));

    let project_order = project_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<Vec<_>>();
    let time_order = time_view
        .iter()
        .map(|item| item.session.external_id.as_str())
        .collect::<Vec<_>>();
    assert_ne!(project_order, time_order);
    assert_eq!(time_order.first().copied(), Some("other-worktree"));

    drop(service);
    let reopened = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("reopen application service");
    let reopened_view = reopened
        .list_recent_conversation_sessions_at(
            RecentConversationSessionListParams {
                view: RecentConversationView::Project,
                window_hours: None,
                limit: Some(50),
                offset: Some(0),
            },
            now,
        )
        .await
        .expect("list recent sessions after reopening database");
    assert_eq!(
        reopened_view
            .iter()
            .map(|item| (
                item.session.external_id.as_str(),
                item.project_path.as_deref()
            ))
            .collect::<Vec<_>>(),
        project_view
            .iter()
            .map(|item| (
                item.session.external_id.as_str(),
                item.project_path.as_deref()
            ))
            .collect::<Vec<_>>()
    );

    drop(reopened);
    fs::remove_dir_all(root).ok();
}

#[test]
fn recent_node_todo_view_serializes_camel_case_and_accepts_snake_case() {
    use crate::model::{MemoryNodeTodo, RecentNodeTodoView, TodoVerdict};

    let disk_todo = MemoryNodeTodo {
        why_pending: "Waiting for IPC test".to_string(),
        next_step: "Run cargo nextest".to_string(),
        verdict: TodoVerdict::Actionable,
        reality_note: Some("Still open".to_string()),
        checked_at: Some("2026-12-29T10:00:00Z".to_string()),
        checked_git_head: Some("06b81226".to_string()),
    };
    let view = RecentTreeNodeView {
        id: "sess1234#T4".to_string(),
        parent_id: None,
        status: RecentNodeStatus::Unexplored,
        label: "Verify IPC casing".to_string(),
        summary: "Verify IPC casing".to_string(),
        recorded_at: Some("2026-12-29T10:00:00Z".to_string()),
        source_session_id: Some("session-1234".to_string()),
        turn_index: Some(4),
        session_title: None,
        source_agent: None,
        session_available: None,
        parent_summary: None,
        kind: None,
        context: None,
        detail: None,
        status_reason: None,
        resolved_by_session_id: None,
        todo: Some(RecentNodeTodoView::from(disk_todo)),
    };

    let json = serde_json::to_value(&view).expect("serialize RecentTreeNodeView");
    let todo_json = json.get("todo").expect("todo field present");
    assert_eq!(
        todo_json.get("whyPending").and_then(|v| v.as_str()),
        Some("Waiting for IPC test")
    );
    assert_eq!(
        todo_json.get("nextStep").and_then(|v| v.as_str()),
        Some("Run cargo nextest")
    );
    assert_eq!(
        todo_json.get("verdict").and_then(|v| v.as_str()),
        Some("actionable")
    );
    assert_eq!(
        todo_json.get("realityNote").and_then(|v| v.as_str()),
        Some("Still open")
    );
    assert_eq!(
        todo_json.get("checkedAt").and_then(|v| v.as_str()),
        Some("2026-12-29T10:00:00Z")
    );
    assert_eq!(
        todo_json.get("checkedGitHead").and_then(|v| v.as_str()),
        Some("06b81226")
    );
    assert!(todo_json.get("why_pending").is_none());

    let parsed_camel: RecentNodeTodoView =
        serde_json::from_value(todo_json.clone()).expect("deserialize camelCase todo");
    let parsed_snake: RecentNodeTodoView = serde_json::from_value(serde_json::json!({
        "why_pending": "Waiting for IPC test",
        "next_step": "Run cargo nextest",
        "verdict": "actionable",
        "reality_note": "Still open",
        "checked_at": "2026-12-29T10:00:00Z",
        "checked_git_head": "06b81226"
    }))
    .expect("deserialize snake_case todo");

    assert_eq!(parsed_camel, parsed_snake);
}
