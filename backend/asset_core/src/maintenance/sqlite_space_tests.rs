use super::*;
use rusqlite::params;
use std::fs;
use uuid::Uuid;

struct TestDatabase {
    dir: PathBuf,
    path: PathBuf,
}

impl TestDatabase {
    fn new(prefix: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("aiw-sqlite-space-{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.db");
        Self { dir, path }
    }

    fn seed(&self, rows: i64) {
        let mut conn = Connection::open(&self.path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = DELETE;
             CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL);",
        )
        .unwrap();
        let body = "x".repeat(2048);
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare("INSERT INTO notes (id, body) VALUES (?1, ?2)")
                .unwrap();
            for id in 0..rows {
                stmt.execute(params![id, body]).unwrap();
            }
        }
        tx.commit().unwrap();
    }

    fn delete_rows(&self, count: i64) {
        let conn = Connection::open(&self.path).unwrap();
        conn.execute(
            "DELETE FROM notes WHERE id IN (SELECT id FROM notes LIMIT ?1)",
            params![count],
        )
        .unwrap();
    }

    fn create_empty_database(&self) {
        drop(Connection::open(&self.path).unwrap());
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).ok();
    }
}

#[test]
fn health_reports_freelist_ratio_for_bloated_database() {
    let db = TestDatabase::new("health-bloated");
    db.seed(600);
    db.delete_rows(500);

    let health = read_database_space_health(&db.path).unwrap();

    assert_eq!(health.auto_vacuum_mode, 0);
    assert_eq!(health.journal_mode, "delete");
    assert!(health.page_size > 0);
    assert!(health.page_count > 0);
    assert!(health.freelist_count > 0);
    assert!(
        health.freelist_ratio > 0.3,
        "expected visible hole ratio, got {}",
        health.freelist_ratio
    );
    assert_eq!(
        health.database_bytes,
        fs::metadata(&db.path).unwrap().len() as i64
    );
}

#[test]
fn health_reports_empty_database_without_division_artifacts() {
    let db = TestDatabase::new("health-empty");
    db.create_empty_database();

    let health = read_database_space_health(&db.path).unwrap();

    assert_eq!(health.page_count, 0);
    assert_eq!(health.freelist_count, 0);
    assert_eq!(health.freelist_ratio, 0.0);
    assert_eq!(health.database_bytes, 0);
}

#[test]
fn health_requires_an_existing_database_file() {
    let db = TestDatabase::new("health-missing");
    let missing = db.dir.join("absent.db");

    let error = read_database_space_health(&missing).unwrap_err();

    assert!(matches!(error, InfraError::NotFound(_)));
}

#[tokio::test]
async fn reclaim_bootstraps_incremental_mode_and_reclaims_freed_pages() {
    let db = TestDatabase::new("reclaim-full");
    db.seed(600);
    db.delete_rows(500);
    let before = read_database_space_health(&db.path).unwrap();

    let report = reclaim_database_space(&db.path, &DatabaseSpaceReclaimOptions::default())
        .await
        .unwrap();

    assert_eq!(report.vacuum_mode, DatabaseSpaceVacuumMode::Full);
    assert_eq!(report.mode_before, 0);
    assert_eq!(report.mode_after, AUTO_VACUUM_INCREMENTAL);
    assert_eq!(report.pages_before, before.page_count);
    assert_eq!(report.freelist_before, before.freelist_count);
    assert_eq!(report.bytes_before, before.database_bytes);
    assert!(report.freelist_before > 0);
    assert_eq!(report.freelist_after, 0);
    assert!(report.pages_after < report.pages_before);
    assert!(report.bytes_after < report.bytes_before);
    assert!(!report.degraded);
    assert_eq!(report.degraded_reason, None);
    assert!(report.duration_ms < 60_000);

    let after = read_database_space_health(&db.path).unwrap();
    assert_eq!(after.auto_vacuum_mode, AUTO_VACUUM_INCREMENTAL);
    assert_eq!(after.freelist_ratio, 0.0);
    assert_eq!(report.pages_after, after.page_count);
    assert_eq!(report.bytes_after, after.database_bytes);
}

#[tokio::test]
async fn reclaim_uses_incremental_vacuum_on_subsequent_runs() {
    let db = TestDatabase::new("reclaim-incremental");
    db.seed(600);
    db.delete_rows(500);
    let first = reclaim_database_space(&db.path, &DatabaseSpaceReclaimOptions::default())
        .await
        .unwrap();
    assert_eq!(first.vacuum_mode, DatabaseSpaceVacuumMode::Full);

    db.delete_rows(50);
    let before = read_database_space_health(&db.path).unwrap();
    assert_eq!(before.auto_vacuum_mode, AUTO_VACUUM_INCREMENTAL);
    assert!(before.freelist_count > 0);

    let second = reclaim_database_space(&db.path, &DatabaseSpaceReclaimOptions::default())
        .await
        .unwrap();

    assert_eq!(second.vacuum_mode, DatabaseSpaceVacuumMode::Incremental);
    assert_eq!(second.mode_before, AUTO_VACUUM_INCREMENTAL);
    assert_eq!(second.mode_after, AUTO_VACUUM_INCREMENTAL);
    assert_eq!(second.pages_before, before.page_count);
    assert!(second.freelist_after < second.freelist_before);
    assert!(second.pages_after <= second.pages_before);
    assert!(!second.degraded);
}

#[tokio::test]
async fn reclaim_stops_at_step_budget_without_degrading() {
    let db = TestDatabase::new("reclaim-budget");
    db.seed(600);
    db.delete_rows(500);
    reclaim_database_space(&db.path, &DatabaseSpaceReclaimOptions::default())
        .await
        .unwrap();

    db.delete_rows(50);
    let before = read_database_space_health(&db.path).unwrap();
    assert!(before.freelist_count > 1);

    let options = DatabaseSpaceReclaimOptions {
        step_pages: 1,
        max_steps: 1,
        ..DatabaseSpaceReclaimOptions::default()
    };
    let report = reclaim_database_space(&db.path, &options).await.unwrap();

    assert_eq!(report.vacuum_mode, DatabaseSpaceVacuumMode::Incremental);
    assert_eq!(report.freelist_after, report.freelist_before - 1);
    assert!(!report.degraded);
    assert_eq!(report.degraded_reason, None);
}

#[tokio::test]
async fn reclaim_skips_when_database_has_no_free_pages() {
    let db = TestDatabase::new("reclaim-skip");
    db.seed(50);

    let report = reclaim_database_space(&db.path, &DatabaseSpaceReclaimOptions::default())
        .await
        .unwrap();

    assert_eq!(report.vacuum_mode, DatabaseSpaceVacuumMode::Skipped);
    assert_eq!(report.mode_before, 0);
    assert_eq!(report.mode_after, 0);
    assert_eq!(report.pages_after, report.pages_before);
    assert_eq!(report.freelist_after, report.freelist_before);
    assert_eq!(report.bytes_after, report.bytes_before);
    assert!(!report.degraded);
    assert_eq!(report.degraded_reason, None);
    // 无空洞时不引导全量 VACUUM，模式保持不变。
    assert_eq!(
        read_database_space_health(&db.path)
            .unwrap()
            .auto_vacuum_mode,
        0
    );
}

#[tokio::test]
async fn reclaim_degrades_when_free_disk_space_is_insufficient() {
    let db = TestDatabase::new("reclaim-disk");
    db.seed(600);
    db.delete_rows(500);
    let before = read_database_space_health(&db.path).unwrap();

    let options = DatabaseSpaceReclaimOptions {
        disk_space_probe: Some(|_| Some(1024)),
        ..DatabaseSpaceReclaimOptions::default()
    };
    let report = reclaim_database_space(&db.path, &options).await.unwrap();

    assert_eq!(report.vacuum_mode, DatabaseSpaceVacuumMode::Skipped);
    assert!(report.degraded);
    let reason = report.degraded_reason.expect("degraded reason");
    assert!(
        reason.contains("磁盘空间不足"),
        "unexpected reason: {reason}"
    );
    assert_eq!(report.mode_after, report.mode_before);
    assert_eq!(report.freelist_after, report.freelist_before);
    assert_eq!(report.bytes_after, before.database_bytes);
    assert_eq!(
        read_database_space_health(&db.path)
            .unwrap()
            .auto_vacuum_mode,
        0
    );
}

#[tokio::test]
async fn reclaim_requires_an_existing_database_file() {
    let db = TestDatabase::new("reclaim-missing");
    let missing = db.dir.join("absent.db");

    let error = reclaim_database_space(&missing, &DatabaseSpaceReclaimOptions::default())
        .await
        .unwrap_err();

    assert!(matches!(error, InfraError::NotFound(_)));
}
