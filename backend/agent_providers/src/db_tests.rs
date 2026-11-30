use super::*;
use sqlx::Row;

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
