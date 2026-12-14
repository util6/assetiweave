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
