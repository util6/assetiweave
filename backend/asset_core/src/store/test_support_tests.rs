use super::*;
use std::sync::Arc;
use uuid::Uuid;

fn unique_cache_dir(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-template-tests-{label}-{}",
        Uuid::new_v4()
    ))
}

fn migration_count_in_file(path: &Path) -> i64 {
    let conn = rusqlite::Connection::open(path).expect("open template with rusqlite");
    conn.query_row("SELECT COUNT(*) FROM _sqlx_migrations", [], |row| {
        row.get(0)
    })
    .expect("count template ledger rows")
}

#[test]
fn migrations_fingerprint_is_deterministic_and_tracks_versions_and_checksums() {
    let base: &[(i64, &[u8])] = &[(1, b"aaa"), (2, b"bbb")];
    let same: &[(i64, &[u8])] = &[(1, b"aaa"), (2, b"bbb")];
    let changed_checksum: &[(i64, &[u8])] = &[(1, b"aaa"), (2, b"bbc")];
    let changed_version: &[(i64, &[u8])] = &[(1, b"aaa"), (3, b"bbb")];
    let added_migration: &[(i64, &[u8])] = &[(1, b"aaa"), (2, b"bbb"), (3, b"ccc")];
    let removed_migration: &[(i64, &[u8])] = &[(1, b"aaa")];

    assert_eq!(migrations_fingerprint(base), migrations_fingerprint(same));
    assert_ne!(
        migrations_fingerprint(base),
        migrations_fingerprint(changed_checksum)
    );
    assert_ne!(
        migrations_fingerprint(base),
        migrations_fingerprint(changed_version)
    );
    assert_ne!(
        migrations_fingerprint(base),
        migrations_fingerprint(added_migration)
    );
    assert_ne!(
        migrations_fingerprint(base),
        migrations_fingerprint(removed_migration)
    );
}

#[tokio::test]
async fn ensure_template_builds_self_contained_single_file_and_rebuilds_when_missing() {
    let cache_dir = unique_cache_dir("cold-start");
    let fingerprint = current_migrations_fingerprint();

    let template = ensure_template(&cache_dir, &fingerprint)
        .await
        .expect("cold start template build");

    assert_eq!(template, template_path(&cache_dir, &fingerprint));
    assert!(template.is_file(), "template snapshot must exist");
    for suffix in ["-wal", "-shm", "-journal"] {
        assert!(
            !sidecar_path(&template, suffix).exists(),
            "template snapshot must not carry {suffix} sidecar"
        );
    }
    assert_eq!(
        migration_count_in_file(&template),
        MIGRATOR.migrations.len() as i64,
        "template must carry the complete migration ledger"
    );
    let temp_leftovers: Vec<_> = fs::read_dir(&cache_dir)
        .expect("read cache dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains(".tmp-"))
        .collect();
    assert!(
        temp_leftovers.is_empty(),
        "cold start must not leave staging temp files behind: {temp_leftovers:?}"
    );

    // Simulate a lost / manually wiped cache entry: the next ensure rebuilds it.
    fs::remove_file(&template).expect("remove cached template");
    let rebuilt = ensure_template(&cache_dir, &fingerprint)
        .await
        .expect("rebuild missing template");

    assert_eq!(rebuilt, template);
    assert!(rebuilt.is_file());
    assert_eq!(
        migration_count_in_file(&rebuilt),
        MIGRATOR.migrations.len() as i64
    );

    // Removing the whole cache directory is also healed on demand.
    fs::remove_dir_all(&cache_dir).expect("remove cache dir");
    let _ = ensure_template(&cache_dir, &fingerprint)
        .await
        .expect("rebuild missing cache dir");
    assert!(template.is_file());

    let _ = fs::remove_dir_all(&cache_dir);
}

#[tokio::test]
async fn ensure_template_separates_distinct_fingerprints_into_distinct_entries() {
    let cache_dir = unique_cache_dir("fingerprint-switch");

    let first = ensure_template(&cache_dir, "fingerprint-one")
        .await
        .expect("build first fingerprint template");
    let second = ensure_template(&cache_dir, "fingerprint-two")
        .await
        .expect("build second fingerprint template");

    assert_ne!(first, second);
    assert!(first.is_file());
    assert!(second.is_file());
    assert!(first.ends_with(template_path(&cache_dir, "fingerprint-one")));
    assert!(second.ends_with(template_path(&cache_dir, "fingerprint-two")));

    let _ = fs::remove_dir_all(&cache_dir);
}

#[test]
fn publish_template_moves_snapshot_when_cache_entry_is_missing() {
    let cache_dir = unique_cache_dir("publish-fresh");
    fs::create_dir_all(&cache_dir).expect("create cache dir");
    let temp = cache_dir.join("snapshot.tmp-1");
    fs::write(&temp, b"fresh snapshot").expect("write temp snapshot");
    let cache_path = template_path(&cache_dir, "fp");

    let published = publish_template(&temp, &cache_path).expect("publish fresh template");

    assert_eq!(published, cache_path);
    assert!(!temp.exists(), "temp snapshot must be consumed");
    assert_eq!(
        fs::read(&cache_path).expect("read published template"),
        b"fresh snapshot"
    );

    let _ = fs::remove_dir_all(&cache_dir);
}

#[test]
fn publish_template_reuses_existing_entry_when_losing_a_rename_race() {
    let cache_dir = unique_cache_dir("publish-race");
    fs::create_dir_all(&cache_dir).expect("create cache dir");
    let cache_path = template_path(&cache_dir, "fp");
    let winner = rusqlite::Connection::open(&cache_path).expect("create winner template");
    winner
        .execute_batch("CREATE TABLE winner_marker (id INTEGER);")
        .expect("populate winner template");
    drop(winner);
    let winner_bytes = fs::read(&cache_path).expect("read winner template bytes");

    let loser_temp = cache_dir.join("snapshot.tmp-loser");
    let loser = rusqlite::Connection::open(&loser_temp).expect("create loser template");
    loser
        .execute_batch("CREATE TABLE loser_marker (id INTEGER);")
        .expect("populate loser template");
    drop(loser);

    let published = publish_template(&loser_temp, &cache_path).expect("publish loser template");

    assert_eq!(published, cache_path);
    assert!(
        !loser_temp.exists(),
        "loser temp snapshot must be cleaned up"
    );
    assert_eq!(
        fs::read(&cache_path).expect("read winner template"),
        winner_bytes,
        "existing valid template must win without being overwritten"
    );

    let _ = fs::remove_dir_all(&cache_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_template_builds_share_cache_without_corruption() {
    let cache_dir = unique_cache_dir("concurrent");
    let fingerprint = current_migrations_fingerprint();
    let barrier = Arc::new(tokio::sync::Barrier::new(4));

    let mut handles = Vec::new();
    for _ in 0..4 {
        let cache_dir = cache_dir.clone();
        let fingerprint = fingerprint.clone();
        let barrier = Arc::clone(&barrier);
        handles.push(tokio::spawn(async move {
            barrier.wait().await;
            ensure_template(&cache_dir, &fingerprint).await
        }));
    }

    let mut paths = Vec::new();
    for handle in handles {
        paths.push(
            handle
                .await
                .expect("join template builder")
                .expect("ensure template"),
        );
    }

    let expected = template_path(&cache_dir, &fingerprint);
    assert!(paths.iter().all(|path| path == &expected));
    assert_eq!(
        migration_count_in_file(&expected),
        MIGRATOR.migrations.len() as i64
    );
    for suffix in ["-wal", "-shm", "-journal"] {
        assert!(!sidecar_path(&expected, suffix).exists());
    }
    let leftovers: Vec<_> = fs::read_dir(&cache_dir)
        .expect("read cache dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| name.contains(".tmp-"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "concurrent builders must clean their staging files: {leftovers:?}"
    );

    let _ = fs::remove_dir_all(&cache_dir);
}

#[test]
fn template_eligibility_rejects_in_memory_and_uri_database_paths() {
    assert!(!is_template_eligible(Path::new("")).expect("empty path eligibility"));
    assert!(!is_template_eligible(Path::new(":memory:")).expect(":memory: path eligibility"));
    assert!(!is_template_eligible(Path::new("file:memdb1?mode=memory"))
        .expect("SQLite URI path eligibility"));
}
