#![allow(clippy::disallowed_methods)]
//! Runtime bootstrap/shutdown tests moved from `asset_core::runtime::tests`
//! during T14 (asset_core no longer depends on `asset_service`).

use asset_service::RuntimeRole;
use std::time::{Duration, Instant};

#[tokio::test]
async fn runtime_config_db_path_matches_injected_path() {
    let temp_db = std::env::temp_dir().join(format!(
        "assetiweave-test-config-{}.db",
        uuid::Uuid::new_v4()
    ));
    let runtime = asset_service::AppService::bootstrap_runtime(temp_db.clone(), RuntimeRole::Cli)
        .await
        .expect("bootstrap test runtime");
    assert_eq!(runtime.config().db_path, temp_db);
    let _ = std::fs::remove_file(&temp_db);
}

#[tokio::test]
async fn non_default_db_path_anchors_memory_root_beside_database() {
    let temp_dir = std::env::temp_dir().join(format!(
        "assetiweave-test-memory-root-{}",
        uuid::Uuid::new_v4()
    ));
    let temp_db = temp_dir.join("db").join("app.db");
    let runtime = asset_service::AppService::bootstrap_runtime(temp_db.clone(), RuntimeRole::Cli)
        .await
        .expect("bootstrap test runtime");

    // 记忆根目录必须锚定在数据库同级的 memories 目录，绝不回落到用户主目录，
    // 否则测试/临时库会读写用户真实的记忆资产。
    assert_eq!(
        runtime.config().memory_root,
        temp_dir.join("db").join("memories")
    );
    assert!(!runtime
        .config()
        .memory_root
        .starts_with(dirs::home_dir().unwrap_or_default()));
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn bootstrap_oneshot_and_resident_host_share_database_and_differ_in_resident_services() {
    let temp_db =
        std::env::temp_dir().join(format!("assetiweave-test-role-{}.db", uuid::Uuid::new_v4()));

    // 1. Bootstrap the in-process CLI role
    let oneshot_runtime =
        asset_service::AppService::bootstrap_runtime(temp_db.clone(), RuntimeRole::Cli)
            .await
            .expect("bootstrap In-Process CLI");
    assert_eq!(oneshot_runtime.config().db_path, temp_db);

    // The CLI role does not start resident background services (event dispatcher)
    assert!(!oneshot_runtime.has_event_dispatcher());

    // Observe persistent data through the initialized database
    let settings_oneshot = oneshot_runtime.app_settings_value();
    assert!(settings_oneshot.is_object());

    // Cleanly shut the CLI runtime down
    let oneshot_report = oneshot_runtime
        .shutdown_with_grace(Duration::from_millis(200))
        .await;
    assert!(oneshot_report.unfinished_task_ids.is_empty());

    // 2. Bootstrap ResidentHost on the exact same database file
    let resident_runtime =
        asset_service::AppService::bootstrap_runtime(temp_db.clone(), RuntimeRole::ResidentHost)
            .await
            .expect("bootstrap ResidentHost");
    assert_eq!(resident_runtime.config().db_path, temp_db);

    // ResidentHost starts the domain event dispatcher as its resident service
    assert!(resident_runtime.has_event_dispatcher());

    // Observe identical persistent settings through the shared database
    let settings_resident = resident_runtime.app_settings_value();
    assert_eq!(settings_oneshot, settings_resident);

    // Cleanly shutdown ResidentHost
    let resident_report = resident_runtime
        .shutdown_with_grace(Duration::from_secs(1))
        .await;
    assert!(resident_report.unfinished_task_ids.is_empty());
    assert!(resident_report.dispatcher_drained);

    let _ = std::fs::remove_file(&temp_db);
}

#[tokio::test]
async fn shutdown_is_idempotent_when_called_twice() {
    let temp_db = std::env::temp_dir().join(format!(
        "assetiweave-test-shutdown-idempotent-{}.db",
        uuid::Uuid::new_v4()
    ));
    let runtime =
        asset_service::AppService::bootstrap_runtime(temp_db.clone(), RuntimeRole::ResidentHost)
            .await
            .expect("bootstrap ResidentHost");

    let first_report = runtime.shutdown_with_grace(Duration::from_secs(5)).await;
    assert!(first_report.is_clean());
    assert!(first_report.dispatcher_drained);
    assert!(first_report.unfinished_task_ids.is_empty());
    assert!(first_report.unfinished_stages.is_empty());

    // Second call to shutdown_with_grace must be idempotent and cleanly return identical stable report
    let second_report = runtime.shutdown_with_grace(Duration::from_secs(5)).await;
    assert!(second_report.is_clean());
    assert!(second_report.dispatcher_drained);
    assert!(second_report.unfinished_task_ids.is_empty());
    assert_eq!(second_report.dispatcher_remaining_events, 0);
    assert_eq!(
        second_report.unfinished_stages,
        first_report.unfinished_stages
    );

    // Task runtime rejects new tasks once stopped
    let spawn_res = runtime.task_runtime().spawn(
        asset_core::tasks::TaskSpec::new(asset_core::tasks::TaskKind::Other, None),
        Box::new(|_| Ok(serde_json::Value::Null)),
    );
    assert!(spawn_res.is_err());

    let _ = std::fs::remove_file(&temp_db);
}

#[tokio::test]
async fn shutdown_deadline_bounds_total_wall_time_across_all_stages() {
    let temp_db = std::env::temp_dir().join(format!(
        "assetiweave-test-shutdown-deadline-{}.db",
        uuid::Uuid::new_v4()
    ));
    let runtime =
        asset_service::AppService::bootstrap_runtime(temp_db.clone(), RuntimeRole::ResidentHost)
            .await
            .expect("bootstrap ResidentHost");

    // 1. Non-cooperative task: sleeps without observing cancellation
    let _ = runtime.task_runtime().spawn(
        asset_core::tasks::TaskSpec::new(asset_core::tasks::TaskKind::Other, None)
            .with_task_id("uncooperative-task"),
        Box::new(|_| {
            std::thread::sleep(Duration::from_millis(800));
            Ok(serde_json::Value::Null)
        }),
    );

    // 2. Slow coordinator: install a slow coordinator that sleeps for 800ms
    let cancel = tokio_util::sync::CancellationToken::new();
    let join = tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(800)).await;
    });
    runtime.register_session_memory_coordinator(cancel, join);

    // 3. Delayed pool close: hold a connection checkout so pool.close() would block
    let _held_connection = runtime.pool().acquire().await.expect("acquire connection");

    // Total grace = 150ms.
    // If each of the 4 stages received a fresh 150ms (or blocked indefinitely),
    // wall time would be >= 4 * 150ms = 600ms.
    // With one absolute deadline, wall time is bounded by 150ms + CI tolerance (< 450ms).
    let grace = Duration::from_millis(150);
    let start = Instant::now();
    let report = runtime.shutdown_with_grace(grace).await;
    let elapsed = start.elapsed();

    assert!(
        elapsed < Duration::from_millis(450),
        "shutdown took {:?}, which exceeds one grace plus tolerance",
        elapsed
    );
    assert!(!report.is_clean());
    assert!(
        report.unfinished_stages.contains(&"tasks".to_string())
            || report
                .unfinished_task_ids
                .contains(&"uncooperative-task".to_string())
    );
    assert!(report
        .unfinished_stages
        .contains(&"session_memory_coordinator".to_string()));
    assert!(report
        .unfinished_stages
        .contains(&"database_pool".to_string()));

    // Idempotency: calling shutdown again immediately returns the same stable report
    let second_report = runtime
        .shutdown_with_grace(Duration::from_millis(100))
        .await;
    assert_eq!(second_report.unfinished_stages, report.unfinished_stages);
    assert_eq!(
        second_report.unfinished_task_ids,
        report.unfinished_task_ids
    );

    drop(_held_connection);
    let _ = std::fs::remove_file(&temp_db);
}
