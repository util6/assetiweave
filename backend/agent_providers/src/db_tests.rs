use super::*;
use sqlx::Row;

/// Version of the self-heal migration under test; everything below it is the "old" schema.
const M003: i64 = 20261203000001;

#[tokio::test]
async fn opens_database_with_wal_foreign_keys_and_m001_tables() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = open_control_plane_pool(&path).await.expect("open");

    let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(&pool)
        .await
        .expect("journal mode");
    assert_eq!(journal.to_ascii_lowercase(), "wal");
    let foreign_keys: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&pool)
        .await
        .expect("foreign keys");
    assert_eq!(foreign_keys, 1);

    let rows = sqlx::query("SELECT name FROM sqlite_master WHERE type = 'table'")
        .fetch_all(&pool)
        .await
        .expect("tables");
    let names: Vec<String> = rows
        .iter()
        .map(|row| row.get::<String, _>("name"))
        .collect();
    for table in [
        "provider_runtimes",
        "provider_instances",
        "provider_status_cache",
        "provider_quota_sources",
    ] {
        assert!(names.contains(&table.to_string()), "missing {table}");
    }
    pool.close().await;
}

#[tokio::test]
async fn reopening_the_same_database_is_idempotent() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let first = open_control_plane_pool(&path).await.expect("first open");
    first.close().await;
    let second = open_control_plane_pool(&path).await.expect("second open");
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'provider_instances'",
    )
    .fetch_one(&second)
    .await
    .expect("count");
    assert_eq!(count, 1);
    second.close().await;
}

/// Opens a pool without running the migration set, so a test can replay an older schema.
async fn raw_pool(path: &std::path::Path) -> SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .expect("raw pool")
}

/// Applies every migration that shipped before `M003`.
async fn migrate_to_m002(pool: &SqlitePool) {
    let previous: Vec<_> = MIGRATOR
        .migrations
        .iter()
        .filter(|migration| migration.version < M003)
        .cloned()
        .collect();
    assert!(!previous.is_empty(), "the pre-M003 schema must exist");
    let legacy = Migrator {
        migrations: std::borrow::Cow::Owned(previous),
        ..Migrator::DEFAULT
    };
    legacy.run(pool).await.expect("legacy migrations");
}

async fn insert_legacy_instance(pool: &SqlitePool, id: &str, driver: &str, launch_args: &str) {
    sqlx::query(
        "INSERT INTO provider_instances (
             instance_id, driver_kind, display_name, enabled, storage_layout,
             launch_args_json, env_overrides_json, created_at, updated_at
         ) VALUES (?, ?, ?, 1, 't3_isolated', ?, '[]', 'now', 'now')",
    )
    .bind(id)
    .bind(driver)
    .bind(driver)
    .bind(launch_args)
    .execute(pool)
    .await
    .expect("legacy instance");
}

async fn insert_error_snapshot(pool: &SqlitePool, id: &str) {
    sqlx::query(
        "INSERT INTO provider_status_cache (
             instance_id, snapshot_json, state, auth_status, checked_at, error_code, error_message
         ) VALUES (?, '{}', 'error', 'unknown', 'now', 'runtime_unavailable', 'probe failed')",
    )
    .bind(id)
    .execute(pool)
    .await
    .expect("error snapshot");
}

async fn layout_of(pool: &SqlitePool, id: &str) -> String {
    sqlx::query_scalar("SELECT storage_layout FROM provider_instances WHERE instance_id = ?")
        .bind(id)
        .fetch_one(pool)
        .await
        .expect("layout")
}

async fn error_snapshot_exists(pool: &SqlitePool, id: &str) -> bool {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM provider_status_cache WHERE instance_id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .expect("count");
    count > 0
}

#[tokio::test]
async fn m003_self_heals_only_the_untouched_default_primary_instance() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let pool = raw_pool(&path).await;
    migrate_to_m002(&pool).await;

    // The untouched built-in default: default id, empty isolation, no customisation.
    insert_legacy_instance(&pool, "codex", "codex", "[]").await;
    insert_error_snapshot(&pool, "codex").await;

    // A user-customised instance of the same driver: different id.
    insert_legacy_instance(&pool, "codex-work", "codex", "[]").await;
    insert_error_snapshot(&pool, "codex-work").await;

    // A row that keeps the default id but carries launch args the user added.
    insert_legacy_instance(&pool, "claude", "claude", "[\"--verbose\"]").await;
    insert_error_snapshot(&pool, "claude").await;

    MIGRATOR.run(&pool).await.expect("run m003 and later");

    assert_eq!(layout_of(&pool, "codex").await, "native_primary");
    assert!(
        !error_snapshot_exists(&pool, "codex").await,
        "the stale error snapshot of the repaired default must be cleared"
    );

    assert_eq!(
        layout_of(&pool, "codex-work").await,
        "t3_isolated",
        "a user-configured instance must not be rewritten"
    );
    assert!(
        error_snapshot_exists(&pool, "codex-work").await,
        "a user-configured instance keeps its own snapshot"
    );

    assert_eq!(
        layout_of(&pool, "claude").await,
        "t3_isolated",
        "launch args count as user customisation"
    );
    assert!(
        error_snapshot_exists(&pool, "claude").await,
        "a customised default id keeps its snapshot"
    );

    pool.close().await;
}

fn decode_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|idx| u8::from_str_radix(&hex[idx..idx + 2], 16).expect("valid hex byte"))
        .collect()
}

#[tokio::test]
async fn open_control_plane_pool_repairs_known_superseded_m003_and_m005_checksums() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let initial = open_control_plane_pool(&path).await.expect("initial open");

    for entry in SUPERSEDED_MIGRATIONS {
        sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = ?2")
            .bind(decode_hex(entry.legacy_checksum))
            .bind(entry.version)
            .execute(&initial)
            .await
            .expect("seed legacy checksum");
    }
    initial.close().await;

    let reopened = open_control_plane_pool(&path)
        .await
        .expect("reopen should realign known superseded checksums");

    for entry in SUPERSEDED_MIGRATIONS {
        let expected = MIGRATOR
            .iter()
            .find(|migration| migration.version == entry.version)
            .expect("migration in MIGRATOR");
        let stored: Vec<u8> =
            sqlx::query_scalar("SELECT checksum FROM _sqlx_migrations WHERE version = ?1")
                .bind(entry.version)
                .fetch_one(&reopened)
                .await
                .expect("stored checksum");
        assert_eq!(
            stored.as_slice(),
            expected.checksum.as_ref(),
            "checksum for migration {} should be aligned",
            entry.version
        );
    }
    reopened.close().await;
}

#[tokio::test]
async fn open_control_plane_pool_still_rejects_unknown_modified_checksums() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("control_plane.sqlite");
    let initial = open_control_plane_pool(&path).await.expect("initial open");

    sqlx::query("UPDATE _sqlx_migrations SET checksum = ?1 WHERE version = 20261203000001")
        .bind(vec![0xAAu8; 48])
        .execute(&initial)
        .await
        .expect("seed unknown checksum");
    initial.close().await;

    let err = open_control_plane_pool(&path)
        .await
        .expect_err("unknown checksum must not be masked");
    assert!(
        matches!(err, ProviderServiceError::Migration(_)),
        "expected Migration error, got {err:?}"
    );
}
