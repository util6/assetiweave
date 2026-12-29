use crate::model::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};
use crate::test_support::AppService;

#[tokio::test]
async fn reproject_memory_views_is_non_destructive_and_stays_isolated() {
    let tmp = std::env::temp_dir().join(format!("reproject-mem-{}", uuid::Uuid::new_v4()));
    let db_path = tmp.join("db").join("app.db");
    std::fs::create_dir_all(tmp.join("db")).unwrap();

    // Sentinel in an unrelated root must stay untouched.
    let foreign_root = tmp.join("memories").join("default");
    std::fs::create_dir_all(foreign_root.join(".state/projects")).unwrap();
    let sentinel = foreign_root.join(".state/projects/sentinel-proj.json");
    std::fs::write(&sentinel, "{\"sentinel\":true}").unwrap();

    let service = AppService::open_with_db_path(db_path).await.unwrap();
    let storage = service.memory_storage();
    assert!(storage
        .root_dir()
        .starts_with(tmp.join("db").join("memories")));

    let mut state = ProjectMemoryState::new("demo-proj");
    state.set_watermark("sess-1", 2);
    let mut tree = TopicTree::new("storage-engine", "Storage Engine");
    tree.root_node_ids.push("abcd1234#T1".to_string());
    tree.nodes.insert(
        "abcd1234#T1".to_string(),
        MemoryTreeNode {
            id: "abcd1234#T1".to_string(),
            parent_id: None,
            topic_id: "storage-engine".to_string(),
            summary: "Init sqlite storage".to_string(),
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
            created_at: "2026-12-01T00:00:00Z".to_string(),
            updated_at: "2026-12-01T00:00:00Z".to_string(),
        },
    );
    state.topic_trees.insert("storage-engine".to_string(), tree);
    storage.init_dirs().unwrap();
    storage
        .write_project_state_atomic("demo-proj", &state)
        .unwrap();

    let report = service
        .reproject_memory_views(&storage)
        .await
        .expect("reproject succeeds");
    assert_eq!(report.projects_reprojected, 1);
    assert_eq!(report.sessions_tracked, 1);
    assert!(storage.projects_dir().join("demo-proj.md").exists());
    assert!(sentinel.exists());
    assert!(storage.state_projects_dir().exists());
    assert!(storage.recent_dir().exists());
    assert!(storage.projects_dir().exists());

    std::fs::remove_dir_all(&tmp).ok();
}
