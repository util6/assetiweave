use super::*;

#[test]
fn archives_legacy_rows_once_without_mutating_database() {
    let env_guard =
        crate::backend::infrastructure::runtime::test_env::ScopedTestEnv::acquire_blocking();
    let root = std::env::temp_dir().join(format!(
        "assetiweave-memory-archive-{}",
        uuid::Uuid::new_v4()
    ));
    let db_path = root.join("legacy.db");
    fs::create_dir_all(&root).expect("create test root");
    let connection = Connection::open(&db_path).expect("create legacy database");
    connection
        .execute_batch(
            "CREATE TABLE memory_items (id TEXT, content TEXT); \
             INSERT INTO memory_items VALUES ('current-item', 'current memory'); \
             CREATE TABLE legacy_memory_items (id TEXT, content TEXT); \
             INSERT INTO legacy_memory_items VALUES ('item-1', 'legacy note');",
        )
        .expect("insert legacy row");
    drop(connection);
    env_guard.set_assetiweave_home(&root);

    let archive = archive_legacy_memory_once(&db_path)
        .expect("archive legacy memory")
        .expect("archive path");
    let first = fs::read_to_string(&archive).expect("read archive");
    assert!(first.contains("legacy note"));
    assert!(!first.contains("current memory"));
    assert!(archive_legacy_memory_once(&db_path)
        .expect("repeat archive")
        .is_some());
    assert_eq!(
        first,
        fs::read_to_string(archive).expect("read stable archive")
    );

    drop(env_guard);
    fs::remove_dir_all(root).expect("remove test root");
}
