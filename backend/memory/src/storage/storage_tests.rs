use super::*;
use crate::model::{MemoryTreeNode, NodeStatus, TopicTree};
use uuid::Uuid;

#[test]
fn test_memory_storage_paths_and_atomic_write_with_redaction() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-storage-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&tmp).expect("create tempdir");
    let storage = MemoryStorage::new_with_root(tmp.clone());

    assert!(storage.recent_dir().ends_with("recent"));
    assert!(storage.projects_dir().ends_with("projects"));
    assert!(storage.global_file().ends_with("MEMORY.md"));
    assert!(storage.state_dir().ends_with(".state"));
    assert!(storage.state_projects_dir().ends_with(".state/projects"));
    assert!(storage
        .state_project_file("my-proj")
        .ends_with(".state/projects/my-proj.json"));
    assert!(storage.state_recent_file().ends_with(".state/recent.json"));

    // Write a markdown with sensitive API token
    let raw_content = "# Project Title\n\nSecret: Bearer abcdefghijklmnopqrstuvwxyz1234567890\n";
    let rel_path = "projects/my-proj.md";
    let written_path = storage
        .write_markdown_atomic(rel_path, raw_content)
        .expect("write atomic");

    assert!(written_path.exists());
    let read_back = storage
        .read_markdown(rel_path)
        .expect("read markdown")
        .expect("content exists");

    // Must be redacted
    assert!(!read_back.contains("abcdefghijklmnopqrstuvwxyz1234567890"));
    assert!(read_back.contains("[REDACTED"));

    // Reading non-existent file returns None
    let missing = storage
        .read_markdown("projects/non_existent.md")
        .expect("read missing");
    assert!(missing.is_none());

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_memory_storage_state_atomic_read_write() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-state-test-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone());

    // 1. Initially missing returns None
    assert!(storage.read_project_state("test-slug").unwrap().is_none());
    assert!(!storage.state_recent_file().exists());

    // 2. Write project state even if .state/projects does not exist yet (auto-creation)
    let mut proj_state = ProjectMemoryState::new("test-slug");
    proj_state.set_watermark("sess-001", 3);
    let node = MemoryTreeNode {
        id: "sess-001#T3".to_string(),
        parent_id: None,
        topic_id: "core-refactor".to_string(),
        summary: "Sensitive token: Bearer abcdefghijklmnopqrstuvwxyz1234567890".to_string(),
        status: NodeStatus::Completed,
        source_session_id: "sess-001".to_string(),
        turn_index: 3,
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
    let payload = crate::model::TopicEvolutionCommitPayload {
        project_slug: "test-slug".to_string(),
        topic_id: "core-refactor".to_string(),
        topic_name: Some("Core Refactoring".to_string()),
        topic_description: None,
        parent_node_id: None,
        parent_new_status: None,
        new_node: node,
        unexplored_siblings: vec![],
    };
    proj_state.apply_evolution(payload).unwrap();

    let path = storage
        .write_project_state_atomic("test-slug", &proj_state)
        .expect("write project state");
    assert!(path.exists());
    assert_eq!(path, storage.state_project_file("test-slug"));

    // Read back and verify redaction
    let loaded = storage
        .read_project_state("test-slug")
        .expect("read state")
        .expect("state exists");
    assert_eq!(loaded.project_slug, "test-slug");
    assert_eq!(loaded.get_watermark("sess-001"), Some(3));
    let tree = loaded.topic_trees.get("core-refactor").unwrap();
    let node_read = tree.nodes.get("sess-001#T3").unwrap();
    assert!(!node_read
        .summary
        .contains("abcdefghijklmnopqrstuvwxyz1234567890"));
    assert!(node_read.summary.contains("[REDACTED"));

    // 3. Verify .state/recent.json is not created
    assert!(!storage.state_recent_file().exists());

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_memory_storage_init_dirs_keeps_cumulative_state_and_no_sessions_dir() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-clear-test-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone());

    // Initialize dirs
    storage.init_dirs().expect("init_dirs");

    // .state and subdirs must exist, but sessions/ must NOT exist
    assert!(storage.state_dir().exists());
    assert!(storage.state_projects_dir().exists());
    assert!(storage.recent_dir().exists());
    assert!(storage.projects_dir().exists());
    assert!(!storage.sessions_dir().exists());

    storage
        .write_markdown_atomic("projects/project-a.md", "# Project A")
        .expect("write project");
    storage
        .write_markdown_atomic("recent/latest.md", "# Recent snapshot")
        .expect("write recent");
    storage
        .write_markdown_atomic("MEMORY.md", "# Global memory")
        .expect("write global");
    let state = ProjectMemoryState::new("proj-a");
    storage
        .write_project_state_atomic("proj-a", &state)
        .expect("write state");

    // init_dirs is idempotent and must never delete accumulated artifacts:
    // 项目记忆是累计真源，存储层不再提供任何全量清空能力。
    storage.init_dirs().expect("init_dirs again");
    assert!(storage.state_project_file("proj-a").exists());
    assert!(storage.global_file().exists());
    assert!(storage.root_dir().join("projects/project-a.md").exists());
    assert!(storage.root_dir().join("recent/latest.md").exists());

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_read_project_state_merged_absorbs_legacy_unfolded_slug() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-merge-test-{}", Uuid::new_v4()));
    // 生产路径下前缀由宿主机主目录确定性推导，这里显式注入等价前缀。
    let storage = MemoryStorage::new_with_root(tmp.clone())
        .with_legacy_slug_prefix(Some("users-fixture".to_string()));
    let canonical = "code-space-foo";
    let legacy = "users-fixture-code-space-foo";

    // 1. 历史未折叠 slug：含一个 unexplored 悬空分支与一条会话水位
    let mut legacy_state = ProjectMemoryState::new(legacy);
    legacy_state.set_watermark("sess-legacy", 4);
    legacy_state.topic_trees.insert(
        "topic-a".to_string(),
        TopicTree {
            topic_id: "topic-a".to_string(),
            topic_name: "Topic A".to_string(),
            description: None,
            root_node_ids: vec!["aaaaaaaa#T1".to_string()],
            nodes: std::collections::HashMap::from([(
                "aaaaaaaa#T1".to_string(),
                MemoryTreeNode {
                    id: "aaaaaaaa#T1".to_string(),
                    parent_id: None,
                    topic_id: "topic-a".to_string(),
                    summary: "历史悬空分支".to_string(),
                    status: NodeStatus::Unexplored,
                    source_session_id: "sess-legacy".to_string(),
                    turn_index: 1,
                    turn_started_at: Some("2026-10-01T10:00:00Z".to_string()),
                    kind: None,
                    context: None,
                    detail: None,
                    status_reason: None,
                    resolved_by_session_id: None,
                    todo: None,
                    created_at: "2026-10-01T10:00:00Z".to_string(),
                    updated_at: "2026-10-01T10:00:00Z".to_string(),
                },
            )]),
        },
    );
    storage
        .write_project_state_atomic(legacy, &legacy_state)
        .expect("write legacy state");

    // 2. 规范 slug：已有一个新主题与同会话的较低水位
    let mut canonical_state = ProjectMemoryState::new(canonical);
    canonical_state.set_watermark("sess-legacy", 2);
    canonical_state
        .topic_trees
        .insert("topic-b".to_string(), TopicTree::new("topic-b", "Topic B"));
    storage
        .write_project_state_atomic(canonical, &canonical_state)
        .expect("write canonical state");

    // 3. 读取即收敛：两个主题并存，水位取最大，旧文件被清理
    let (merged, absorbed) = storage
        .read_project_state_merged(canonical)
        .expect("merged read");
    let merged = merged.expect("merged state exists");
    assert_eq!(absorbed, vec![legacy.to_string()]);
    assert!(merged.topic_trees.contains_key("topic-a"));
    assert!(merged.topic_trees.contains_key("topic-b"));
    assert_eq!(merged.get_watermark("sess-legacy"), Some(4));

    assert!(!storage.state_project_file(legacy).exists());
    assert!(storage.state_project_file(canonical).exists());

    // 4. 幂等：再次读取不再产生吸收，内容保持一致
    let (again, absorbed_again) = storage
        .read_project_state_merged(canonical)
        .expect("merged read again");
    assert!(absorbed_again.is_empty());
    assert_eq!(
        again.expect("state exists").topic_trees.len(),
        merged.topic_trees.len()
    );

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_read_project_state_merged_readonly_merges_without_side_effects() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-ro-merge-test-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone())
        .with_legacy_slug_prefix(Some("users-fixture".to_string()));
    let canonical = "code-space-bar";
    let legacy = "users-fixture-code-space-bar";

    let mut legacy_state = ProjectMemoryState::new(legacy);
    legacy_state.set_watermark("sess-legacy", 5);
    legacy_state.topic_trees.insert(
        "topic-legacy".to_string(),
        TopicTree::new("topic-legacy", "Legacy"),
    );
    storage
        .write_project_state_atomic(legacy, &legacy_state)
        .expect("write legacy state");

    let mut canonical_state = ProjectMemoryState::new(canonical);
    canonical_state.set_watermark("sess-legacy", 2);
    canonical_state.topic_trees.insert(
        "topic-canonical".to_string(),
        TopicTree::new("topic-canonical", "Canonical"),
    );
    storage
        .write_project_state_atomic(canonical, &canonical_state)
        .expect("write canonical state");

    let legacy_md = storage.projects_dir().join(format!("{legacy}.md"));
    storage
        .write_markdown_atomic(format!("projects/{legacy}.md"), "# legacy projection")
        .expect("write legacy markdown");

    let legacy_json_before = std::fs::read(storage.state_project_file(legacy)).unwrap();
    let canonical_json_before = std::fs::read(storage.state_project_file(canonical)).unwrap();
    let legacy_md_before = std::fs::read(&legacy_md).unwrap();
    let legacy_mtime_before = std::fs::metadata(storage.state_project_file(legacy))
        .unwrap()
        .modified()
        .unwrap();

    // 纯读合并：两个主题并存、水位取最大。
    let (merged, absorbed) = storage
        .read_project_state_merged_readonly(canonical)
        .expect("read-only merge");
    let merged = merged.expect("merged state exists");
    assert_eq!(absorbed, vec![legacy.to_string()]);
    assert!(merged.topic_trees.contains_key("topic-legacy"));
    assert!(merged.topic_trees.contains_key("topic-canonical"));
    assert_eq!(merged.get_watermark("sess-legacy"), Some(5));

    // 全程无副作用：历史文件仍在、内容未变、canonical 未被重写、Markdown 未刷新。
    assert!(storage.state_project_file(legacy).exists());
    assert_eq!(
        std::fs::read(storage.state_project_file(legacy)).unwrap(),
        legacy_json_before
    );
    assert_eq!(
        std::fs::read(storage.state_project_file(canonical)).unwrap(),
        canonical_json_before
    );
    assert_eq!(std::fs::read(&legacy_md).unwrap(), legacy_md_before);
    assert_eq!(
        std::fs::metadata(storage.state_project_file(legacy))
            .unwrap()
            .modified()
            .unwrap(),
        legacy_mtime_before
    );

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_write_project_state_atomic_with_subpath_slug() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-subpath-test-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone());

    let slug = "nested/sub/module-project";
    let state = ProjectMemoryState::new(slug);
    let written = storage
        .write_project_state_atomic(slug, &state)
        .expect("write subpath project state");

    assert!(written.exists());
    assert_eq!(written, storage.state_project_file(slug));

    let loaded = storage
        .read_project_state(slug)
        .expect("read state")
        .expect("state exists");
    assert_eq!(loaded.project_slug, slug);

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_read_project_state_merged_ignores_unrelated_prefixed_state() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-merge-scope-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone())
        .with_legacy_slug_prefix(Some("users-fixture".to_string()));

    // 一个恰好以 `-code-space-foo` 结尾、但不是由 home 前缀推导出来的其它项目
    let unrelated = "teammate-code-space-foo";
    let mut unrelated_state = ProjectMemoryState::new(unrelated);
    unrelated_state.set_watermark("sess-other", 9);
    storage
        .write_project_state_atomic(unrelated, &unrelated_state)
        .expect("write unrelated state");

    let (merged, absorbed) = storage
        .read_project_state_merged("code-space-foo")
        .expect("merged read");
    assert!(
        absorbed.is_empty(),
        "只允许吸收由 home 前缀确定性推导出的历史 slug"
    );
    assert!(merged.is_none());
    assert!(
        storage.state_project_file(unrelated).exists(),
        "其它项目的状态文件绝不能被当作历史文件删除"
    );

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_watermarks_atomic_read_write_and_auto_migration() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-wm-test-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone());

    // 1. Initially missing returns None
    assert!(storage.read_watermarks_raw().unwrap().is_none());

    // 2. Prepare two project states with session watermarks
    let mut proj1 = ProjectMemoryState::new("proj-alpha");
    proj1.set_watermark("00000000-aaaa-bbbb-cccc-111111111111", 3);
    proj1.set_watermark("00000000-aaaa-bbbb-cccc-333333333333", 2);
    storage
        .write_project_state_atomic("proj-alpha", &proj1)
        .unwrap();

    let mut proj2 = ProjectMemoryState::new("proj-beta");
    proj2.set_watermark("00000000-aaaa-bbbb-cccc-222222222222", 5);
    proj2.set_watermark("00000000-aaaa-bbbb-cccc-333333333333", 8); // higher watermark
    storage
        .write_project_state_atomic("proj-beta", &proj2)
        .unwrap();

    assert!(!storage.state_watermarks_file().exists());

    // 3. First call to load_or_migrate_watermarks triggers lossless migration
    let migrated = storage.load_or_migrate_watermarks().unwrap();
    assert!(storage.state_watermarks_file().exists());

    assert_eq!(
        migrated.get_watermark("00000000-aaaa-bbbb-cccc-111111111111"),
        Some(3)
    );
    assert_eq!(
        migrated.get_watermark("00000000-aaaa-bbbb-cccc-222222222222"),
        Some(5)
    );
    assert_eq!(
        migrated.get_watermark("00000000-aaaa-bbbb-cccc-333333333333"),
        Some(8)
    );

    // Also look up by 8-char short ID
    assert_eq!(migrated.get_watermark("11111111"), Some(3));
    assert_eq!(migrated.get_watermark("22222222"), Some(5));
    assert_eq!(migrated.get_watermark("33333333"), Some(8));

    // 4. Subsequent read_watermarks_raw returns Some without scanning projects
    let loaded = storage
        .read_watermarks_raw()
        .unwrap()
        .expect("watermarks file exists");
    assert_eq!(loaded.get_watermark("33333333"), Some(8));

    // 5. Atomic write with updated watermark
    let mut updated = loaded;
    updated.set_watermark("11111111", 10, Some("proj-alpha".to_string()), true);
    storage.write_watermarks_atomic(&updated).unwrap();

    let re_read = storage.read_watermarks_raw().unwrap().unwrap();
    assert_eq!(re_read.get_watermark("11111111"), Some(10));
    assert_eq!(
        re_read.get_watermark("00000000-aaaa-bbbb-cccc-111111111111"),
        Some(10)
    );

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_watermarks_migration_preserves_distinct_colliding_full_session_ids() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-wm-collision-{}", Uuid::new_v4()));
    let storage = MemoryStorage::new_with_root(tmp.clone());

    let sess_a = format!("conversation-session-deadbeef{}", "a".repeat(56));
    let sess_b = format!("conversation-session-deadbeef{}", "b".repeat(56));

    let mut proj1 = ProjectMemoryState::new("proj-alpha");
    proj1.set_watermark(&sess_a, 3);
    storage
        .write_project_state_atomic("proj-alpha", &proj1)
        .unwrap();

    let mut proj2 = ProjectMemoryState::new("proj-beta");
    proj2.set_watermark(&sess_b, 8);
    storage
        .write_project_state_atomic("proj-beta", &proj2)
        .unwrap();

    let migrated = storage.load_or_migrate_watermarks().unwrap();
    assert_eq!(migrated.sessions.len(), 2);
    assert!(migrated.sessions.contains_key(&sess_a));
    assert!(migrated.sessions.contains_key(&sess_b));
    assert_eq!(migrated.get_watermark(&sess_a), Some(3));
    assert_eq!(migrated.get_watermark(&sess_b), Some(8));

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_migrate_legacy_default_dir_flattens_idempotently() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-mem-flatten-{}", Uuid::new_v4()));
    let legacy_default = tmp.join("default");
    std::fs::create_dir_all(legacy_default.join("projects")).unwrap();
    std::fs::create_dir_all(legacy_default.join("recent")).unwrap();
    std::fs::create_dir_all(legacy_default.join(".state/projects")).unwrap();
    std::fs::write(legacy_default.join("MEMORY.md"), "# Global\n").unwrap();
    std::fs::write(legacy_default.join("projects/alpha.md"), "# Alpha\n").unwrap();
    std::fs::write(legacy_default.join("recent/2026-12-14.md"), "# Recent\n").unwrap();
    std::fs::write(legacy_default.join(".state/recent.json"), "{}").unwrap();

    let storage = MemoryStorage::new_with_root(tmp.clone());
    assert!(storage.global_file().is_file());
    assert!(storage.projects_dir().join("alpha.md").is_file());
    assert!(storage.recent_dir().join("2026-12-14.md").is_file());
    assert!(storage.state_recent_file().is_file());
    assert!(!legacy_default.exists());

    // Second construction is an idempotent no-op
    let storage_again = MemoryStorage::new_with_root(tmp.clone());
    assert_eq!(
        std::fs::read_to_string(storage_again.global_file()).unwrap(),
        "# Global\n"
    );

    std::fs::remove_dir_all(tmp).ok();
}

#[test]
fn test_migrate_legacy_default_dir_merges_existing_subdirs_without_overwriting() {
    let tmp = std::env::temp_dir().join(format!("assetiweave-mem-merge-{}", Uuid::new_v4()));
    std::fs::create_dir_all(tmp.join(".state/projects")).unwrap();
    std::fs::create_dir_all(tmp.join("projects")).unwrap();
    std::fs::write(tmp.join("projects/existing.md"), "# Existing New\n").unwrap();

    let legacy_default = tmp.join("default");
    std::fs::create_dir_all(legacy_default.join(".state/projects")).unwrap();
    std::fs::create_dir_all(legacy_default.join("projects")).unwrap();
    std::fs::write(legacy_default.join(".state/recent.json"), "{\"ok\":true}").unwrap();
    std::fs::write(legacy_default.join(".state/projects/a.json"), "{}").unwrap();
    std::fs::write(legacy_default.join("projects/old.md"), "# Old\n").unwrap();

    let storage = MemoryStorage::new_with_root(tmp.clone());
    assert!(storage.state_recent_file().is_file());
    assert!(storage.state_project_file("a").is_file());
    assert!(storage.projects_dir().join("old.md").is_file());
    assert_eq!(
        std::fs::read_to_string(storage.projects_dir().join("existing.md")).unwrap(),
        "# Existing New\n"
    );
    assert!(!legacy_default.exists());

    // Now verify collision keeps destination file intact without overwriting
    let legacy_collision = tmp.join("default");
    std::fs::create_dir_all(legacy_collision.join("projects")).unwrap();
    std::fs::write(
        legacy_collision.join("projects/existing.md"),
        "# Legacy Stale\n",
    )
    .unwrap();
    std::fs::write(legacy_collision.join("projects/extra.md"), "# Extra\n").unwrap();

    let _storage2 = MemoryStorage::new_with_root(tmp.clone());
    assert_eq!(
        std::fs::read_to_string(tmp.join("projects/existing.md")).unwrap(),
        "# Existing New\n"
    );
    assert!(tmp.join("projects/extra.md").is_file());
    assert!(legacy_collision.join("projects/existing.md").is_file());

    std::fs::remove_dir_all(tmp).ok();
}
