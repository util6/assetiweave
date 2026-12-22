use super::*;
use asset_core::domain::system::database_space::DatabaseSpaceVacuumMode;
use asset_core::infrastructure::tasks::TaskState;
use std::path::PathBuf;

/// 托管任务的结果只经 `snapshot.result` 暴露；反序列化同时校验契约字段名。
fn report_from_snapshot(
    snapshot: &asset_core::infrastructure::tasks::TaskSnapshot,
) -> DatabaseSpaceReclaimReport {
    let raw = snapshot.result.as_ref().expect("task result payload");
    serde_json::from_value(raw.clone()).expect("reclaim report contract")
}

fn temp_database_path(prefix: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-db-space-{prefix}-{}.sqlite",
        uuid::Uuid::new_v4()
    ))
}

/// 制造真实空洞：写入带体积的行再整表删除，`freelist` 才会真正增长。
async fn seed_freed_pages(service: &AppService, rows: i64) {
    let pool = service.pool();
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS space_probe_rows (id INTEGER PRIMARY KEY, body TEXT NOT NULL)",
    )
    .execute(pool)
    .await
    .expect("create probe table");
    let body = "x".repeat(2048);
    for id in 0..rows {
        sqlx::query("INSERT INTO space_probe_rows (id, body) VALUES (?1, ?2)")
            .bind(id)
            .bind(&body)
            .execute(pool)
            .await
            .expect("insert probe row");
    }
    sqlx::query("DELETE FROM space_probe_rows")
        .execute(pool)
        .await
        .expect("delete probe rows");
}

#[tokio::test]
async fn database_space_health_reads_the_live_database() {
    let db_path = temp_database_path("health");
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");

    let health = service.database_space_health().await.expect("health");

    assert!(health.page_size > 0);
    assert!(health.page_count > 0);
    assert!(health.database_bytes > 0);
    assert!(health.page_count == 0 || health.freelist_ratio <= 1.0);
}

#[tokio::test]
async fn reclaim_task_runs_the_pipeline_and_shrinks_a_bloated_database() {
    let db_path = temp_database_path("reclaim");
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");
    // 新建库默认已是 auto_vacuum = INCREMENTAL（#487）；此处回退为 NONE 以继续验证存量老库的全量切换路径。
    let mut conn = service
        .db
        .write_pool()
        .expect("write pool")
        .acquire()
        .await
        .expect("acquire");
    sqlx::query("PRAGMA auto_vacuum = NONE")
        .execute(&mut *conn)
        .await
        .expect("set auto_vacuum none");
    sqlx::query("VACUUM")
        .execute(&mut *conn)
        .await
        .expect("vacuum to none");
    drop(conn);
    seed_freed_pages(&service, 400).await;

    let before = service.database_space_health().await.expect("health");
    assert!(
        before.freelist_count > 0,
        "seed must produce free pages, got {}",
        before.freelist_count
    );

    let handle = service
        .start_database_space_reclaim_task()
        .expect("start reclaim task");
    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("finished snapshot");

    assert_eq!(
        snapshot.state,
        TaskState::Succeeded,
        "task failed: {:?}",
        snapshot.error
    );
    // ADR-0017：必须前置声明至少 2 个阶段。
    assert!(
        snapshot.stages.len() >= 2,
        "pipeline must declare multiple stages, got {:?}",
        snapshot.stages
    );

    let report = report_from_snapshot(&snapshot);
    assert_eq!(report.vacuum_mode, DatabaseSpaceVacuumMode::Full);
    assert_eq!(
        report.mode_after,
        asset_core::infrastructure::sqlite_space::AUTO_VACUUM_INCREMENTAL
    );
    assert!(report.freelist_after < report.freelist_before);
    assert!(
        report.bytes_after < report.bytes_before,
        "expected a smaller database: {} -> {}",
        report.bytes_before,
        report.bytes_after
    );
    assert!(!report.degraded);
}

#[tokio::test]
async fn reclaim_task_keeps_incremental_mode_on_a_second_run() {
    let db_path = temp_database_path("second-run");
    let service = AppService::open_with_db_path(db_path.clone())
        .await
        .expect("open service");
    seed_freed_pages(&service, 200).await;

    let first = service
        .start_database_space_reclaim_task()
        .expect("start first reclaim task");
    let first_snapshot = first
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("first finished snapshot");
    assert_eq!(first_snapshot.state, TaskState::Succeeded);
    let first_report = report_from_snapshot(&first_snapshot);
    let pages_after_first = first_report.pages_after;

    let second = service
        .start_database_space_reclaim_task()
        .expect("start second reclaim task");
    let second_snapshot = second
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("second finished snapshot");
    assert_eq!(second_snapshot.state, TaskState::Succeeded);
    let second_report = report_from_snapshot(&second_snapshot);

    // 第二次运行已在 INCREMENTAL 模式：要么渐进回收，要么无空洞跳过，绝不重复全量重建。
    assert_ne!(second_report.vacuum_mode, DatabaseSpaceVacuumMode::Full);
    assert_eq!(
        second_report.mode_before,
        asset_core::infrastructure::sqlite_space::AUTO_VACUUM_INCREMENTAL
    );
    assert!(second_report.pages_after <= pages_after_first);
    assert!(!second_report.degraded);
}
