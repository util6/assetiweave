use super::*;
use sqlx::AssertSqlSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn temp_db_path(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-db-pool-{label}-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir.join("app.db")
}

fn cleanup_db(db_path: &Path) {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}

async fn pragma_i64(conn: &mut sqlx::SqliteConnection, name: &str) -> i64 {
    sqlx::query_scalar(AssertSqlSafe(format!("PRAGMA {name}")))
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("PRAGMA {name}: {e}"))
}

async fn pragma_text(conn: &mut sqlx::SqliteConnection, name: &str) -> String {
    sqlx::query_scalar(AssertSqlSafe(format!("PRAGMA {name}")))
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("PRAGMA {name}: {e}"))
}

#[tokio::test]
async fn resident_host_profile_enforces_split_pool_pragmas_and_query_only() {
    let db_path = temp_db_path("resident-pragmas");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open resident db");

    // All 4 read connections carry query_only=1, 8 MiB cache, 64 MiB mmap.
    let mut read_conns = Vec::new();
    for _ in 0..4 {
        read_conns.push(db.read_pool().acquire().await.expect("acquire read conn"));
    }
    for conn in &mut read_conns {
        assert_eq!(pragma_i64(conn, "query_only").await, 1);
        assert_eq!(pragma_i64(conn, "cache_size").await, -8_000);
        assert_eq!(pragma_i64(conn, "mmap_size").await, 64 * 1024 * 1024);
        assert_eq!(
            pragma_text(conn, "journal_mode").await.to_ascii_lowercase(),
            "wal"
        );
        assert_eq!(pragma_i64(conn, "foreign_keys").await, 1);
        assert_eq!(pragma_i64(conn, "synchronous").await, 1);
    }
    drop(read_conns);

    // Write pool has 8 MiB cache, 0 mmap, query_only=0.
    let mut wconn = db
        .write_pool()
        .expect("write pool")
        .acquire()
        .await
        .expect("acquire write");
    assert_eq!(pragma_i64(&mut wconn, "query_only").await, 0);
    assert_eq!(pragma_i64(&mut wconn, "cache_size").await, -8_000);
    assert_eq!(pragma_i64(&mut wconn, "mmap_size").await, 0);
    drop(wconn);

    // Executing DML on read_pool must fail due to query_only=ON.
    let err = sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) VALUES ('ro-test', 1, '{}', 'now')",
    )
    .execute(db.read_pool())
    .await
    .expect_err("read_pool must reject writes");
    assert!(
        err.to_string().to_ascii_lowercase().contains("readonly"),
        "expected readonly error, got: {err}"
    );

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn cli_profile_enforces_compact_budget_and_readonly_handle_rejects_writes() {
    let db_path = temp_db_path("cli-pragmas");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open cli db");

    let mut rconn = db.read_pool().acquire().await.expect("acquire read");
    assert_eq!(pragma_i64(&mut rconn, "query_only").await, 1);
    assert_eq!(pragma_i64(&mut rconn, "cache_size").await, -2_000);
    assert_eq!(pragma_i64(&mut rconn, "mmap_size").await, 0);
    drop(rconn);

    let mut wconn = db
        .write_pool()
        .expect("write pool")
        .acquire()
        .await
        .expect("acquire write");
    assert_eq!(pragma_i64(&mut wconn, "cache_size").await, -2_000);
    assert_eq!(pragma_i64(&mut wconn, "mmap_size").await, 0);
    drop(wconn);

    let ro = Database::from_readonly_pool(db.read_pool().clone());
    assert!(ro.write_pool().is_err());
    assert!(ro.begin_write().await.is_err());

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn dual_pool_concurrent_writes_and_reads_have_zero_517_errors() {
    let db_path = temp_db_path("concurrent-no-517");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("open db");

    let stop = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for worker in 0..2 {
        let db_clone = db.clone();
        let stop_clone = stop.clone();
        handles.push(tokio::spawn(async move {
            let mut ok = 0usize;
            let mut err_517 = 0usize;
            let mut seq = 0usize;
            while !stop_clone.load(Ordering::Relaxed) {
                seq += 1;
                match db_clone.begin_write().await {
                    Ok(mut tx) => {
                        let key = format!("stress-{worker}-{seq}");
                        let _ = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM app_settings")
                            .fetch_one(&mut *tx)
                            .await;
                        sqlx::query(
                            "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) VALUES (?1, 1, '{}', 'now')",
                        )
                        .bind(key)
                        .execute(&mut *tx)
                        .await
                        .expect("write inside begin_write");
                        tx.commit().await.expect("commit begin_write");
                        ok += 1;
                    }
                    Err(e) => {
                        if e.to_string().contains("517") {
                            err_517 += 1;
                        } else {
                            panic!("unexpected write error: {e}");
                        }
                    }
                }
            }
            (ok, err_517)
        }));
    }

    let mut reads = 0usize;
    let start = tokio::time::Instant::now();
    let mut interval = tokio::time::interval(Duration::from_millis(20)); // ~50 QPS
    while start.elapsed() < Duration::from_millis(600) {
        interval.tick().await;
        let _cnt: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM app_settings")
            .fetch_one(db.read_pool())
            .await
            .expect("concurrent read must succeed");
        reads += 1;
    }
    stop.store(true, Ordering::Relaxed);

    let mut total_writes = 0usize;
    let mut total_517 = 0usize;
    for h in handles {
        let (w, e) = h.await.expect("writer join");
        total_writes += w;
        total_517 += e;
    }

    assert!(reads >= 15, "expected at least 15 reads, got {reads}");
    assert!(
        total_writes >= 2,
        "expected writers to progress, got {total_writes}"
    );
    assert_eq!(
        total_517, 0,
        "must have zero SQLITE_BUSY_SNAPSHOT (517) errors"
    );

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

#[test]
fn retryable_db_lock_matching_uses_exact_sqlite_busy_codes() {
    for msg in [
        "error returned from database: (code: 5) database is locked",
        "error returned from database: (code: 261) SQLITE_BUSY_RECOVERY",
        "error returned from database: (code: 517) snapshot changed",
        "error returned from database: (code: 773) timeout",
        "database table is locked",
        "SQLITE_BUSY",
        "Resource temporarily unavailable",
        "pool timed out while waiting for an open connection",
    ] {
        assert!(
            is_retryable_db_lock_message(msg),
            "expected retryable for: {msg}"
        );
    }

    for msg in [
        "error returned from database: (code: 516) SQLITE_ABORT_ROLLBACK",
        "error returned from database: (code: 520) SQLITE_READONLY_CANTINIT",
        "error returned from database: (code: 522) SQLITE_IOERR_READ",
        "error returned from database: (code: 526) SQLITE_FULL",
        "error returned from database: (code: 531) SQLITE_CONSTRAINT_CHECK",
        "error returned from database: (code: 1299) NOT NULL constraint failed",
        "busy_timeout pragma syntax error",
    ] {
        assert!(
            !is_retryable_db_lock_message(msg),
            "expected non-retryable for: {msg}"
        );
    }

    #[derive(Debug)]
    struct FakeDbError {
        code: &'static str,
        message: &'static str,
    }
    impl std::fmt::Display for FakeDbError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(self.message)
        }
    }
    impl std::error::Error for FakeDbError {}
    impl sqlx::error::DatabaseError for FakeDbError {
        fn message(&self) -> &str {
            self.message
        }
        fn code(&self) -> Option<std::borrow::Cow<'_, str>> {
            Some(std::borrow::Cow::Borrowed(self.code))
        }
        fn as_error(&self) -> &(dyn std::error::Error + Send + Sync + 'static) {
            self
        }
        fn as_error_mut(&mut self) -> &mut (dyn std::error::Error + Send + Sync + 'static) {
            self
        }
        fn into_error(self: Box<Self>) -> Box<dyn std::error::Error + Send + Sync + 'static> {
            self
        }
        fn kind(&self) -> sqlx::error::ErrorKind {
            sqlx::error::ErrorKind::Other
        }
    }

    for code in ["5", "261", "517", "773"] {
        let err = sqlx::Error::Database(Box::new(FakeDbError {
            code,
            message: "lock",
        }));
        assert!(is_retryable_db_lock_error(&err), "code {code} must retry");
    }
    for code in ["516", "520", "522", "526", "531", "1299"] {
        let err = sqlx::Error::Database(Box::new(FakeDbError {
            code,
            message: "database is locked text inside unrelated error",
        }));
        assert!(
            !is_retryable_db_lock_error(&err),
            "explicit non-busy code {code} must NOT retry"
        );
    }
}

#[tokio::test]
async fn fresh_database_enables_incremental_auto_vacuum_and_one_time_markers() {
    let db_path = temp_db_path("auto-vacuum-markers");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open fresh db");

    let mut rconn = db.read_pool().acquire().await.expect("acquire read");
    assert_eq!(
        pragma_i64(&mut rconn, "auto_vacuum").await,
        2,
        "fresh database must enable PRAGMA auto_vacuum = INCREMENTAL (2)"
    );
    drop(rconn);

    for marker_id in [
        "conversation.turn_identity_repair_v1",
        "conversation.path_convergence_v1",
        "conversation.subagent_session_fold_v1",
    ] {
        let count: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM app_settings WHERE settings_id = ?1")
                .bind(marker_id)
                .fetch_one(db.read_pool())
                .await
                .expect("check marker");
        assert_eq!(count, 1, "expected one-time marker {marker_id}");
    }

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn open_readonly_database_handles_missing_clean_closed_pending_wal_and_write_lock() {
    // 1. Missing DB returns NotFound and creates zero files.
    let missing_dir =
        std::env::temp_dir().join(format!("assetiweave-ro-missing-{}", uuid::Uuid::new_v4()));
    let missing_db = missing_dir.join("app.db");
    let err = match open_readonly_database(&missing_db, DatabasePoolProfile::Cli).await {
        Ok(_) => panic!("missing db must fail"),
        Err(err) => err,
    };
    assert!(matches!(err, StoreError::NotFound(_)), "got {err:?}");
    assert!(!missing_db.exists(), "missing db file must not be created");
    assert!(!missing_dir.exists(), "missing dir must not be created");

    // 2. Clean-closed WAL (no -wal/-shm sidecars) opens cleanly and rejects writes.
    let db_path = temp_db_path("ro-clean-closed");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("init db");
    sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) VALUES ('probe-row', 1, '{\"ok\":true}', 'now')",
    )
    .execute(db.write_pool().expect("write pool"))
    .await
    .expect("insert probe");
    let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(db.write_pool().expect("write pool"))
        .await;
    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;
    let _ = std::fs::remove_file(db_path.with_file_name("app.db-wal"));
    let _ = std::fs::remove_file(db_path.with_file_name("app.db-shm"));

    let ro = open_readonly_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open clean-closed WAL readonly");
    assert!(ro.write_pool().is_err());
    let val: String = sqlx::query_scalar(
        "SELECT settings_json FROM app_settings WHERE settings_id = 'probe-row'",
    )
    .fetch_one(ro.read_pool())
    .await
    .expect("read probe row");
    assert_eq!(val, "{\"ok\":true}");
    let write_err = sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) VALUES ('ro-deny', 1, '{}', 'now')",
    )
    .execute(ro.read_pool())
    .await
    .expect_err("readonly must reject writes");
    assert!(
        write_err
            .to_string()
            .to_ascii_lowercase()
            .contains("readonly"),
        "expected readonly error, got {write_err}"
    );
    ro.read_pool().close().await;

    // 3. Pending WAL + active external BEGIN IMMEDIATE lock: read-only succeeds immediately.
    let writer = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open writer");
    let mut tx = writer.begin_write().await.expect("hold BEGIN IMMEDIATE");
    sqlx::query(
        "INSERT INTO app_settings (settings_id, schema_version, settings_json, updated_at) VALUES ('locked-committed-probe', 1, '{}', 'now')",
    )
    .execute(&mut *tx)
    .await
    .expect("write inside tx");
    tx.commit().await.expect("commit probe into WAL");

    let mut held_tx = writer.begin_write().await.expect("acquire blocking lock");
    sqlx::query("DELETE FROM app_settings WHERE settings_id = 'non-existent'")
        .execute(&mut *held_tx)
        .await
        .expect("acquire reserved write lock");

    let ro_locked = open_readonly_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("readonly open must bypass writer lock");
    let started = std::time::Instant::now();
    let seen: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_settings WHERE settings_id = 'locked-committed-probe'",
    )
    .fetch_one(ro_locked.read_pool())
    .await
    .expect("readonly must see pending WAL row while write lock held");
    assert_eq!(seen, 1, "pending WAL row must be visible (no immutable=1)");
    assert!(
        started.elapsed() < Duration::from_millis(300),
        "readonly query blocked on write lock: {:?}",
        started.elapsed()
    );
    ro_locked.read_pool().close().await;
    held_tx.rollback().await.expect("release held tx");
    writer.read_pool().close().await;
    writer.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}

#[tokio::test]
async fn reopen_after_new_session_sync_short_circuits_all_startup_markers_with_zero_writes() {
    let db_path = temp_db_path("markers-short-circuit");
    let db = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("init db");

    // Insert a brand-new session and turn after initial migration markers are stamped.
    sqlx::query(
        "INSERT OR IGNORE INTO conversation_adapters (\
            id, name, kind, version, enabled, trust_state, capabilities, input_kinds, created_at, updated_at\
         ) VALUES ('adp-1', 'Adapter', 'external', '1.0.0', 1, 'trusted', '[]', '[]', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z')",
    )
    .execute(db.write_pool().expect("write pool"))
    .await
    .expect("insert adapter");
    sqlx::query(
        "INSERT OR IGNORE INTO conversation_streams (\
            id, adapter_id, name, kind, location, created_at, updated_at\
         ) VALUES ('src-1', 'adp-1', 'Source', 'directory', '/tmp/src-1', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z')",
    )
    .execute(db.write_pool().expect("write pool"))
    .await
    .expect("insert stream");
    let (new_sid, new_tail) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src-1", "ext-new");
    sqlx::query(
        "INSERT INTO conversation_sessions (\
            session_id, id_hash_tail, source_id, adapter_id, external_id, title, missing, created_at, imported_at\
         ) VALUES (?1, ?2, 'src-1', 'adp-1', 'ext-new', 'New Session', 0, '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z')",
    )
    .bind(new_sid.as_slice())
    .bind(new_tail.as_slice())
    .execute(db.write_pool().expect("write pool"))
    .await
    .expect("insert session");
    sqlx::query(
        "INSERT INTO conversation_turns (\
            session_id, turn_index, id_key, started_at, imported_at, content_hash\
         ) VALUES (?1, 0, X'0102030405060708', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z', ?2)",
    )
    .bind(new_sid.as_slice())
    .bind([7u8; 32].as_slice())
    .execute(db.write_pool().expect("write pool"))
    .await
    .expect("insert turn");

    // Record marker rows before reopening.
    let markers_before: Vec<(String, String)> = sqlx::query_as(
        "SELECT settings_id, updated_at FROM app_settings \
         WHERE settings_id IN (\
            'conversation.turn_identity_repair_v1',\
            'conversation.path_convergence_v1',\
            'conversation.subagent_session_fold_v1'\
         ) ORDER BY settings_id",
    )
    .fetch_all(db.read_pool())
    .await
    .expect("read markers before");
    assert_eq!(markers_before.len(), 3);

    // Independent watcher connection checks PRAGMA data_version across reopen.
    let watcher = connect_read_pool(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open watcher");
    let mut wconn = watcher.acquire().await.expect("acquire watcher");
    let dv_before = pragma_i64(&mut wconn, "data_version").await;

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;

    let reopened = open_migrated_database(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("reopen migrated db");
    let dv_after = pragma_i64(&mut wconn, "data_version").await;
    assert_eq!(
        dv_after, dv_before,
        "reopening a migrated DB after new session insert must execute zero writes"
    );

    let markers_after: Vec<(String, String)> = sqlx::query_as(
        "SELECT settings_id, updated_at FROM app_settings \
         WHERE settings_id IN (\
            'conversation.turn_identity_repair_v1',\
            'conversation.path_convergence_v1',\
            'conversation.subagent_session_fold_v1'\
         ) ORDER BY settings_id",
    )
    .fetch_all(reopened.read_pool())
    .await
    .expect("read markers after");
    assert_eq!(
        markers_after, markers_before,
        "one-time markers must not be rewritten on steady-state reopen"
    );

    drop(wconn);
    watcher.close().await;
    reopened.read_pool().close().await;
    reopened.write_pool().expect("write pool").close().await;
    cleanup_db(&db_path);
}
