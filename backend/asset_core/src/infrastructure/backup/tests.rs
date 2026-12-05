use super::*;
use crate::backend::infrastructure::sqlite_space::read_database_space_health;
use rusqlite::Connection;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use uuid::Uuid;

#[test]
fn configured_backup_directories_include_default_and_custom_paths() {
    let root = unique_temp_path("assetiweave-backup-config");
    let default_root = root.join("default");
    let custom_root = root.join("custom");
    let settings = json!({
        "dataBackup": {
            "customDirectory": custom_root.to_string_lossy()
        }
    });

    let directories = configured_backup_directories(default_root.clone(), &settings)
        .expect("configure backup directories");

    assert_eq!(directories, vec![default_root, custom_root]);
}

#[test]
fn configured_backup_directories_skip_empty_custom_path() {
    let default_root = unique_temp_path("assetiweave-backup-default");
    let settings = json!({
        "dataBackup": {
            "customDirectory": " "
        }
    });

    let directories = configured_backup_directories(default_root.clone(), &settings)
        .expect("configure backup directories");

    assert_eq!(directories, vec![default_root]);
}

#[test]
fn backup_database_to_directories_creates_readable_snapshots() {
    let root = unique_temp_path("assetiweave-backup-snapshot");
    let db_path = root.join("app.db");
    fs::create_dir_all(&root).expect("create root");
    let conn = Connection::open(&db_path).expect("open source db");
    conn.execute_batch(
        r#"
            PRAGMA journal_mode=WAL;
            CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);
            INSERT INTO notes (body) VALUES ('asset data');
            "#,
    )
    .expect("seed source db");

    let first_target = root.join("first");
    let second_target = root.join("second");
    let report =
        backup_database_to_directories(&db_path, &[first_target.clone(), second_target.clone()])
            .expect("backup database");

    assert_eq!(report.targets.len(), 2);
    assert!(report.errors.is_empty());
    assert!(!report.degraded);
    for target in report.targets {
        assert!(
            target.compacted,
            "snapshot should come from VACUUM INTO: {target:?}"
        );
        assert_eq!(target.degraded_reason, None);
        let backup_path = PathBuf::from(target.backup_path);
        assert!(backup_path.is_file());
        assert!(backup_path.starts_with(&first_target) || backup_path.starts_with(&second_target));
        let backup_conn = Connection::open(backup_path).expect("open backup db");
        let integrity: String = backup_conn
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .expect("verify backup integrity");
        assert_eq!(integrity, "ok");
        let body: String = backup_conn
            .query_row("SELECT body FROM notes WHERE id = 1", [], |row| row.get(0))
            .expect("read backup row");
        assert_eq!(body, "asset data");
    }
}

#[test]
fn backup_compacts_fragmented_database_without_degradation() {
    let root = unique_temp_path("assetiweave-backup-compact");
    fs::create_dir_all(&root).expect("create root");
    let db_path = root.join("app.db");
    let source_bytes = seed_fragmented_database(&db_path);

    let health = read_database_space_health(&db_path).expect("read source health");
    assert!(
        health.freelist_count > 0,
        "test fixture must leave free pages behind"
    );

    let report = backup_database_to_directories(&db_path, &[root.join("target")])
        .expect("backup fragmented database");

    assert_eq!(report.targets.len(), 1);
    assert!(!report.degraded, "healthy VACUUM INTO must not degrade");
    let target = &report.targets[0];
    assert!(target.compacted, "VACUUM INTO snapshot must be compacted");
    assert_eq!(target.degraded_reason, None);

    let backup_bytes = fs::metadata(&target.backup_path)
        .expect("backup metadata")
        .len();
    assert!(
        backup_bytes * 2 < source_bytes,
        "compacted snapshot ({backup_bytes} bytes) should be far smaller than the fragmented source ({source_bytes} bytes)"
    );

    let backup_conn = Connection::open(&target.backup_path).expect("open backup db");
    let integrity: String = backup_conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .expect("verify backup integrity");
    assert_eq!(integrity, "ok");

    assert!(
        report.space_reclaim.is_none(),
        "the backup path must never bootstrap auto_vacuum: the full VACUUM belongs to the explicit maintenance entry"
    );
}

#[tokio::test]
async fn backup_reclaims_incrementally_when_the_database_is_already_incremental() {
    use crate::backend::infrastructure::sqlite_space::{
        read_database_space_health, reclaim_database_space, DatabaseSpaceReclaimOptions,
    };

    let root = unique_temp_path("assetiweave-backup-incremental");
    let db_path = root.join("app.db");
    fs::create_dir_all(&root).expect("create root");
    seed_fragmented_database(&db_path);
    // 显式维护入口完成一次引导，之后备份路径才允许做渐进回收。
    reclaim_database_space(&db_path, &DatabaseSpaceReclaimOptions::default())
        .await
        .expect("bootstrap incremental auto_vacuum");
    assert_eq!(
        read_database_space_health(&db_path)
            .expect("read health")
            .auto_vacuum_mode,
        crate::backend::infrastructure::sqlite_space::AUTO_VACUUM_INCREMENTAL
    );

    let conn = Connection::open(&db_path).expect("open source db");
    conn.execute_batch("DELETE FROM payloads;")
        .expect("fragment table again");
    drop(conn);

    let report =
        backup_database_to_directories(&db_path, &[root.join("target")]).expect("backup database");

    let reclaim = report
        .space_reclaim
        .expect("an INCREMENTAL database must get a post-backup reclaim summary");
    assert!(reclaim.bytes_after <= reclaim.bytes_before);
    assert!(
        !reclaim.degraded,
        "bounded incremental reclaim should not degrade: {reclaim:?}"
    );
}

#[test]
fn backup_degrades_to_fallback_copy_when_vacuum_is_locked() {
    let root = unique_temp_path("assetiweave-backup-degraded");
    fs::create_dir_all(&root).expect("create root");
    let db_path = root.join("app.db");
    seed_rollback_journal_database(&db_path);

    let locker = Connection::open(&db_path).expect("open lock connection");
    locker
        .execute_batch("BEGIN EXCLUSIVE;")
        .expect("hold exclusive lock");

    let policy = SnapshotPolicy {
        busy_timeout: Duration::from_millis(20),
        retry_delays: [Duration::from_millis(1); 3],
    };
    let target_dir = root.join("target");
    let (result, logs) = capture_warn_logs(|| {
        backup_database_to_directories_with_policy(&db_path, &[target_dir], &policy)
    });
    locker.execute_batch("ROLLBACK;").ok();

    let report = result.expect("degraded backup should still produce a snapshot");
    assert!(report.degraded, "any degraded target must mark the report");
    assert_eq!(report.targets.len(), 1);
    let target = &report.targets[0];
    assert!(
        !target.compacted,
        "checkpoint_and_copy fallback is an uncompacted copy"
    );
    let reason = target
        .degraded_reason
        .as_deref()
        .expect("degraded target must carry a reason");
    assert!(
        reason.contains("VACUUM"),
        "degraded reason should name the failed statement: {reason}"
    );

    let backup_path = PathBuf::from(&target.backup_path);
    assert!(backup_path.is_file(), "fallback copy must exist on disk");
    let backup_conn = Connection::open(&backup_path).expect("open fallback copy");
    let integrity: String = backup_conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .expect("verify fallback integrity");
    assert_eq!(integrity, "ok");

    assert!(logs.contains("WARN"), "degradation must be logged: {logs}");
    assert!(
        logs.contains("checkpoint_and_copy"),
        "warn log must name the fallback: {logs}"
    );
    assert!(
        logs.contains("vacuum_error"),
        "warn log must carry the vacuum error field: {logs}"
    );
    assert!(
        logs.contains("backup_path"),
        "warn log must carry the backup path field: {logs}"
    );
}

#[test]
fn backup_fails_when_source_database_is_missing() {
    let root = unique_temp_path("assetiweave-backup-missing");
    fs::create_dir_all(&root).expect("create root");

    let error = backup_database_to_directories(&root.join("app.db"), &[root.join("target")])
        .expect_err("missing source database must fail");

    assert!(
        matches!(
            error,
            crate::backend::infrastructure::InfraError::NotFound(_)
        ),
        "unexpected error: {error}"
    );
}

#[test]
fn backup_fails_without_partial_success_when_every_target_fails() {
    let root = unique_temp_path("assetiweave-backup-blocked");
    fs::create_dir_all(&root).expect("create root");
    let db_path = root.join("app.db");
    seed_rollback_journal_database(&db_path);

    let blocked_target = root.join("blocked-target");
    fs::write(&blocked_target, b"not a directory").expect("occupy target path with a file");

    let error = backup_database_to_directories(&db_path, &[blocked_target])
        .expect_err("unwritable target must not produce a partial success report");

    assert!(
        matches!(
            error,
            crate::backend::infrastructure::InfraError::External(_)
        ),
        "unexpected error: {error}"
    );
    assert!(
        error.to_string().contains("not a directory"),
        "error should explain the blocked target: {error}"
    );
}

fn seed_fragmented_database(db_path: &Path) -> u64 {
    let conn = Connection::open(db_path).expect("open source db");
    conn.execute_batch(
        "PRAGMA auto_vacuum = NONE;
         PRAGMA journal_mode = DELETE;
         CREATE TABLE payloads (id INTEGER PRIMARY KEY, body BLOB NOT NULL);",
    )
    .expect("seed schema");
    {
        let mut statement = conn
            .prepare("INSERT INTO payloads (body) VALUES (?1)")
            .expect("prepare insert");
        let chunk = vec![0x5au8; 2048];
        for _ in 0..512 {
            statement
                .execute(rusqlite::params![chunk.as_slice()])
                .expect("insert payload");
        }
    }
    conn.execute("DELETE FROM payloads WHERE id > 1", [])
        .expect("fragment table");
    let source_bytes = fs::metadata(db_path).expect("source metadata").len();
    drop(conn);
    source_bytes
}

fn seed_rollback_journal_database(db_path: &Path) {
    let conn = Connection::open(db_path).expect("open source db");
    conn.execute_batch(
        "PRAGMA journal_mode = DELETE;
         CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);
         INSERT INTO notes (body) VALUES ('locked snapshot');",
    )
    .expect("seed source db");
}

/// 捕获当前线程上的 WARN 级日志，用于断言降级不是静默的。
fn capture_warn_logs<T>(action: impl FnOnce() -> T) -> (T, String) {
    struct BufferWriter(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for BufferWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .expect("lock log buffer")
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let buffer = Arc::new(Mutex::new(Vec::new()));
    let writer_buffer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_target(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(move || BufferWriter(writer_buffer.clone()))
        .finish();

    let result = tracing::subscriber::with_default(subscriber, action);
    let logs = String::from_utf8(buffer.lock().expect("lock log buffer").clone())
        .expect("logs should be valid utf-8");
    (result, logs)
}

fn unique_temp_path(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()))
}

#[test]
fn backup_pipeline_trims_managed_backups_and_reports_retention() {
    let root = unique_temp_path("assetiweave-backup-retention");
    let db_path = root.join("app.db");
    let target_dir = root.join("target");
    fs::create_dir_all(&target_dir).expect("create target dir");
    let conn = Connection::open(&db_path).expect("open source db");
    conn.execute_batch(
        r#"
            PRAGMA journal_mode=WAL;
            CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);
            INSERT INTO notes (body) VALUES ('asset data');
            "#,
    )
    .expect("seed source db");
    drop(conn);

    // 目录里预置 12 份旧的托管备份 + 1 份用户手工副本。
    for index in 0..12 {
        let path = target_dir.join(format!(
            "assetiweave-app-20250101-00{index:04}-{index:08x}.db"
        ));
        fs::write(&path, vec![0_u8; 16]).expect("write legacy managed backup");
    }
    let manual = target_dir.join("app.db.bak_20240101");
    fs::write(&manual, vec![0_u8; 8]).expect("write manual backup");

    let report = backup_database_to_directories(&db_path, std::slice::from_ref(&target_dir))
        .expect("backup database");

    assert_eq!(report.targets.len(), 1);
    let target = &report.targets[0];
    // 新建的这份是最新的，必然保留；超出上限的旧托管备份按时间淘汰。
    assert!(PathBuf::from(&target.backup_path).is_file());
    assert_eq!(
        target.retention.kept_files, DEFAULT_MAX_MANAGED_FILES,
        "retention must trim the directory down to the configured cap"
    );
    assert_eq!(target.retention.removed_files.len(), 3);
    assert_eq!(target.retention.removed_bytes, 48);
    assert!(
        manual.is_file(),
        "user-created external backups are never deleted"
    );
    assert_eq!(target.retention.unmanaged_files, 1);
    assert_eq!(target.retention.unmanaged_bytes, 8);
}
