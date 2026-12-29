use crate::model::{
    BatchMemoryCommitItem, BatchMemoryCommitPlan, MemoryNodeKind, MemoryNodeStatusPatch,
    MemoryNodeTodo, MemoryTreeNode, NodeStatus, SkippedSessionWatermark, TodoVerdict,
    TopicEvolutionCommitPayload,
};
use crate::test_support::AppService;
use uuid::Uuid;

fn make_node(
    id: &str,
    parent_id: Option<&str>,
    topic_id: &str,
    session_id: &str,
    turn: u32,
    status: NodeStatus,
    summary: &str,
) -> MemoryTreeNode {
    MemoryTreeNode {
        id: id.to_string(),
        parent_id: parent_id.map(str::to_string),
        topic_id: topic_id.to_string(),
        summary: summary.to_string(),
        status,
        source_session_id: session_id.to_string(),
        turn_index: turn,
        turn_started_at: Some("2026-12-28T10:00:00Z".to_string()),
        kind: Some(MemoryNodeKind::Task),
        context: Some("整理批提交契约".to_string()),
        detail: Some("全内存校验通过后再写盘".to_string()),
        status_reason: None,
        resolved_by_session_id: None,
        todo: (status == NodeStatus::Unexplored).then(|| MemoryNodeTodo {
            why_pending: "等待双通道集成".to_string(),
            next_step: "接入 memory.cognition commit".to_string(),
            verdict: TodoVerdict::Unverified,
            reality_note: None,
            checked_at: None,
            checked_git_head: None,
        }),
        created_at: "2026-12-28T10:00:00Z".to_string(),
        updated_at: "2026-12-28T10:00:00Z".to_string(),
    }
}

#[tokio::test]
async fn batch_commit_rolls_back_zero_disk_writes_on_validation_failure() {
    let tmp = std::env::temp_dir().join(format!("aiw-batch-rollback-{}", Uuid::new_v4()));
    let db_dir = tmp.join("db");
    std::fs::create_dir_all(&db_dir).unwrap();
    let service = AppService::open_with_db_path(db_dir.join("app.db"))
        .await
        .unwrap();
    let storage = service.memory_storage();

    // Seed an initial valid state first so we can verify byte-identical preservation on failed batch.
    let seed_plan = BatchMemoryCommitPlan {
        commits: vec![BatchMemoryCommitItem {
            payload: TopicEvolutionCommitPayload {
                project_slug: "proj-a".to_string(),
                topic_id: "topic-1".to_string(),
                topic_name: Some("Topic 1".to_string()),
                topic_description: Some("初始主题".to_string()),
                parent_node_id: None,
                parent_new_status: None,
                new_node: make_node(
                    "aaaa1111#T1",
                    None,
                    "topic-1",
                    "conversation-session-aaaa1111-full",
                    1,
                    NodeStatus::Unexplored,
                    "初始待办",
                ),
                unexplored_siblings: vec![],
            },
            scanned_to_turn: Some(1),
        }],
        node_updates: vec![],
        skipped_watermarks: vec![],
    };
    let seed_outcome = service
        .commit_memory_batch_atomic_in(seed_plan, &storage)
        .await
        .expect("seed batch succeeds");
    assert_eq!(seed_outcome.commits_applied, 1);
    assert_eq!(seed_outcome.watermarks_advanced, 1);
    assert!(!storage.state_last_sync_file().exists());

    let state_before = std::fs::read(storage.state_project_file("proj-a")).unwrap();
    let md_before = std::fs::read(storage.projects_dir().join("proj-a.md")).unwrap();
    let wm_before = std::fs::read(storage.state_watermarks_file()).unwrap();

    // Second batch has a valid commit #1 followed by an invalid node_update #2 (missing node).
    let failing_plan = BatchMemoryCommitPlan {
        commits: vec![BatchMemoryCommitItem {
            payload: TopicEvolutionCommitPayload {
                project_slug: "proj-a".to_string(),
                topic_id: "topic-1".to_string(),
                topic_name: Some("Topic 1".to_string()),
                topic_description: Some("不应落盘".to_string()),
                parent_node_id: Some("aaaa1111#T1".to_string()),
                parent_new_status: None,
                new_node: make_node(
                    "bbbb2222#T2",
                    Some("aaaa1111#T1"),
                    "topic-1",
                    "conversation-session-bbbb2222-full",
                    2,
                    NodeStatus::Completed,
                    "不应写入",
                ),
                unexplored_siblings: vec![],
            },
            scanned_to_turn: Some(2),
        }],
        node_updates: vec![MemoryNodeStatusPatch {
            project_slug: "proj-a".to_string(),
            node_id: "missing#T99".to_string(),
            new_status: NodeStatus::Completed,
            status_reason: Some("不存在".to_string()),
            resolved_by_session_id: None,
        }],
        skipped_watermarks: vec![SkippedSessionWatermark {
            project_slug: "proj-a".to_string(),
            session_id: "conversation-session-cccc3333-full".to_string(),
            turn: 3,
        }],
    };
    let err = service
        .commit_memory_batch_atomic_in(failing_plan, &storage)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("missing#T99"));

    assert_eq!(
        std::fs::read(storage.state_project_file("proj-a")).unwrap(),
        state_before
    );
    assert_eq!(
        std::fs::read(storage.projects_dir().join("proj-a.md")).unwrap(),
        md_before
    );
    assert_eq!(
        std::fs::read(storage.state_watermarks_file()).unwrap(),
        wm_before
    );
    assert!(!storage.state_last_sync_file().exists());

    std::fs::remove_dir_all(tmp).ok();
}

#[tokio::test]
async fn batch_commit_applies_updates_without_writing_last_sync_and_resets_single_session() {
    let tmp = std::env::temp_dir().join(format!("aiw-batch-apply-{}", Uuid::new_v4()));
    let db_dir = tmp.join("db");
    std::fs::create_dir_all(&db_dir).unwrap();
    let service = AppService::open_with_db_path(db_dir.join("app.db"))
        .await
        .unwrap();
    let storage = service.memory_storage();

    let sess_a = format!("conversation-session-1111aaaa{}", "a".repeat(56));
    let sess_b = format!("conversation-session-2222bbbb{}", "b".repeat(56));
    let sess_skip = format!("conversation-session-3333cccc{}", "c".repeat(56));

    let plan = BatchMemoryCommitPlan {
        commits: vec![
            BatchMemoryCommitItem {
                payload: TopicEvolutionCommitPayload {
                    project_slug: "proj-x".to_string(),
                    topic_id: "t-main".to_string(),
                    topic_name: Some("主线".to_string()),
                    topic_description: Some("统一批提交测试".to_string()),
                    parent_node_id: None,
                    parent_new_status: None,
                    new_node: make_node(
                        "1111aaaa#T1",
                        None,
                        "t-main",
                        &sess_a,
                        1,
                        NodeStatus::Unexplored,
                        "待闭环节点",
                    ),
                    unexplored_siblings: vec![],
                },
                scanned_to_turn: Some(4),
            },
            BatchMemoryCommitItem {
                payload: TopicEvolutionCommitPayload {
                    project_slug: "proj-x".to_string(),
                    topic_id: "t-main".to_string(),
                    topic_name: None,
                    topic_description: None,
                    parent_node_id: None,
                    parent_new_status: None,
                    new_node: make_node(
                        "2222bbbb#T2",
                        None,
                        "t-main",
                        &sess_b,
                        2,
                        NodeStatus::Completed,
                        "已闭环里程碑",
                    ),
                    unexplored_siblings: vec![],
                },
                scanned_to_turn: Some(2),
            },
        ],
        node_updates: vec![MemoryNodeStatusPatch {
            project_slug: "proj-x".to_string(),
            node_id: "1111aaaa#T1".to_string(),
            new_status: NodeStatus::Completed,
            status_reason: Some("已被后续提交覆盖".to_string()),
            resolved_by_session_id: Some(sess_b.clone()),
        }],
        skipped_watermarks: vec![SkippedSessionWatermark {
            project_slug: "proj-x".to_string(),
            session_id: sess_skip.clone(),
            turn: 5,
        }],
    };

    let outcome = service
        .commit_memory_batch_atomic_in(plan, &storage)
        .await
        .expect("batch succeeds");
    assert_eq!(outcome.commits_applied, 2);
    assert_eq!(outcome.node_updates_applied, 1);
    assert_eq!(outcome.watermarks_advanced, 3);
    assert_eq!(outcome.touched_projects, vec!["proj-x".to_string()]);
    assert!(!storage.state_last_sync_file().exists());

    let state = storage.read_project_state("proj-x").unwrap().unwrap();
    let tree = state.topic_trees.get("t-main").unwrap();
    assert_eq!(tree.description.as_deref(), Some("统一批提交测试"));
    let updated_node = tree.nodes.get("1111aaaa#T1").unwrap();
    assert_eq!(updated_node.status, NodeStatus::Completed);
    assert_eq!(
        updated_node.status_reason.as_deref(),
        Some("已被后续提交覆盖")
    );
    assert_eq!(
        updated_node.resolved_by_session_id.as_deref(),
        Some(sess_b.as_str())
    );

    let md = storage
        .read_markdown("projects/proj-x.md")
        .unwrap()
        .unwrap();
    assert!(md.contains("> 统一批提交测试"));
    assert!(md.contains("[任务] 待闭环节点"));
    assert!(md.contains("  - 结论：已被后续提交覆盖"));
    assert!(!md.contains("  - 搁置："));

    let ledger = storage.read_watermarks_raw().unwrap().unwrap();
    assert_eq!(ledger.get_watermark(&sess_a), Some(4));
    assert_eq!(ledger.get_watermark(&sess_b), Some(2));
    assert_eq!(ledger.get_watermark(&sess_skip), Some(5));
    assert!(!ledger.get_record(&sess_skip).unwrap().has_signal);

    // Resetting single session removes it from both watermarks.json AND project session_watermarks.
    assert!(service
        .reset_memory_session_watermark_in(&sess_a, &storage)
        .await
        .unwrap());
    let ledger_after = storage.read_watermarks_raw().unwrap().unwrap();
    assert_eq!(ledger_after.get_watermark(&sess_a), None);
    assert_eq!(ledger_after.get_watermark(&sess_b), Some(2));
    assert_eq!(ledger_after.get_watermark(&sess_skip), Some(5));

    let state_after = storage.read_project_state("proj-x").unwrap().unwrap();
    assert_eq!(state_after.get_watermark(&sess_a), None);
    assert_eq!(state_after.get_watermark(&sess_b), Some(2));

    std::fs::remove_dir_all(tmp).ok();
}
