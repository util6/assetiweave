use super::*;

#[test]
fn index_roots_are_isolated_by_database() {
    let root = std::env::temp_dir().join("assetiweave-index-root-test");
    assert_ne!(
        conversation_search_index_root(&root.join("app.db")),
        conversation_search_index_root(&root.join("other.db"))
    );
    assert_eq!(
        conversation_search_index_root(&root.join("app.db")),
        index_root_owner_directory(&root.join("app.db")).join("index")
    );
}

#[test]
fn legacy_default_search_index_dir_is_atomically_adopted_and_idempotent() {
    let root = std::env::temp_dir().join(format!("assetiweave-index-adopt-{}", Uuid::new_v4()));
    let db_path = root.join("app.db");
    let owner_dir = index_root_owner_directory(&db_path);
    let legacy = owner_dir.join(LEGACY_DEFAULT_TENANT_INDEX_DIR);
    let generation = legacy.join("generation-abc");
    write_sized_file(&generation.join("meta.json"), 16);

    assert!(migrate_legacy_default_search_index_dir_if_needed(&db_path).expect("adopt legacy dir"));
    let target = conversation_search_index_root(&db_path);
    assert!(target.join("generation-abc").join("meta.json").is_file());
    assert!(!legacy.exists());

    // Idempotent second call returns false and preserves target.
    assert!(!migrate_legacy_default_search_index_dir_if_needed(&db_path)
        .expect("idempotent second call"));
    assert!(target.join("generation-abc").join("meta.json").is_file());
    let _ = fs::remove_dir_all(root);
}

/// 构造指定字节数的文件（内容无关，只校验落盘大小）。
fn write_sized_file(path: &Path, size: usize) {
    fs::create_dir_all(path.parent().expect("file has parent")).expect("create parent directory");
    fs::write(path, vec![b'x'; size]).expect("write sized fixture file");
}

/// 把目录 mtime 拨到 `age` 之前，使「上一代」的选取不依赖创建顺序。
fn age_directory(path: &Path, age: std::time::Duration) {
    let modified = std::time::SystemTime::now()
        .checked_sub(age)
        .expect("subtract age from now");
    fs::File::open(path)
        .expect("open directory handle")
        .set_modified(modified)
        .expect("set directory mtime");
}

#[test]
fn measure_index_disk_usage_reports_active_total_and_orphans() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-index-disk-usage-{}", Uuid::new_v4()));
    let active = root.join("generation-active");
    let previous = root.join("generation-previous");
    let orphan = root.join("generation-abandoned");
    let orphan_temporary = root.join("generation-inflight.tmp");

    write_sized_file(&active.join("segment-a"), 100);
    write_sized_file(&active.join("meta.json"), 24);
    write_sized_file(&previous.join("segment-a"), 200);
    write_sized_file(&orphan.join("segment-a"), 300);
    write_sized_file(&orphan_temporary.join("segment-a"), 50);

    age_directory(&previous, std::time::Duration::from_secs(60 * 60));
    age_directory(&orphan, std::time::Duration::from_secs(2 * 60 * 60));

    let usage = measure_index_disk_usage(&root, Some("generation-active"), None)
        .expect("measure index disk usage");

    assert_eq!(usage.active_size_bytes, 124);
    assert_eq!(usage.total_disk_bytes, 674);
    assert_eq!(usage.orphan_generation_count, 2);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn measure_index_disk_usage_returns_zeroes_for_a_missing_root() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-index-disk-missing-{}", Uuid::new_v4()));
    let usage = measure_index_disk_usage(&root, None, None).expect("measure missing index root");
    assert_eq!(usage, IndexDiskUsage::default());
}

#[cfg(unix)]
#[test]
fn search_index_directories_are_private_to_the_current_user() {
    use std::os::unix::fs::PermissionsExt;
    let root =
        std::env::temp_dir().join(format!("assetiweave-index-permissions-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create permissions fixture");
    set_private_directory_permissions(&root).expect("set private permissions");
    let mode = fs::metadata(&root)
        .expect("read permissions")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn singleton_reader_cache_reuses_handle_sees_updates_and_evicts_on_cleanup() {
    let root = std::env::temp_dir().join(format!("assetiweave-index-cache-{}", Uuid::new_v4()));
    let mut builder = StreamingIndexGeneration::create(&root).expect("create generation");
    builder
        .add_documents(&[ConversationSearchDocument::scoped_document(
            "card",
            "session",
            "s1",
            "d1",
            "answer",
            "answer",
            "Cache Test",
            "initial searchable token alpha",
            "codex",
            "src-1",
            "/tmp",
            "t1",
            "p1",
        )])
        .expect("add doc");
    let gen_info = builder.finish(None).expect("finish generation");

    let first = open_cached_index(&gen_info.generation_path).expect("open cached first");
    let second = open_cached_index(&gen_info.generation_path).expect("open cached second");
    assert!(
        Arc::ptr_eq(&first, &second),
        "repeated opens must reuse the cached IndexReader instance"
    );

    let (count, _) = apply_session_documents_to_generation(
        &gen_info.generation_path,
        &["s1".to_string()],
        &[ConversationSearchDocument::scoped_document(
            "card",
            "session",
            "s1",
            "d2",
            "answer",
            "answer",
            "Cache Test",
            "updated searchable token beta",
            "codex",
            "src-1",
            "/tmp",
            "t1",
            "p1",
        )],
    )
    .expect("incremental update");
    assert_eq!(count, 1);

    let matches = search_generation_index(
        &gen_info.generation_path,
        &ConversationCardQuery {
            query: "beta".to_string(),
            record_kind: "session".to_string(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: true,
            include_cards: true,
            include_answers: true,
            limit: 10,
            offset: 0,
            adapter_id: None,
            source_id: None,
            project_path: None,
        },
    )
    .expect("search updated doc");
    assert_eq!(matches.total_count, 1);
    assert_eq!(matches.hits[0].document_id, "d2");

    evict_cached_index(&gen_info.generation_path);
    let after_evict = open_cached_index(&gen_info.generation_path).expect("reopen after evict");
    assert!(
        !Arc::ptr_eq(&first, &after_evict),
        "evicting the cache must drop the previous Arc handle"
    );
    evict_cached_index(&gen_info.generation_path);
    let _ = fs::remove_dir_all(root);
}
