use super::*;
use sqlx::Row;

async fn count_memory_usage_events_sqlx(
    pool: &SqlitePool,
    memory_kind: &str,
    memory_id: &str,
) -> StoreResult<i64> {
    let count = sqlx::query_scalar(
        "SELECT COUNT(*) FROM memory_usage_events WHERE memory_kind = ?1 AND memory_id = ?2",
    )
    .bind(memory_kind)
    .bind(memory_id)
    .fetch_one(pool)
    .await?;
    Ok(count)
}

async fn list_memory_usage_events_sqlx(
    pool: &SqlitePool,
    memory_kind: &str,
    memory_id: &str,
) -> StoreResult<Vec<(String, String, String)>> {
    let rows = sqlx::query(
        "SELECT use_kind, use_id, used_at FROM memory_usage_events WHERE memory_kind = ?1 AND memory_id = ?2 ORDER BY used_at, use_kind, use_id",
    )
    .bind(memory_kind)
    .bind(memory_id)
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok((
                row.try_get("use_kind")?,
                row.try_get("use_id")?,
                row.try_get("used_at")?,
            ))
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn test_memory_usage_events_record_count_and_list() {
    let path = std::env::temp_dir().join(format!(
        "assetiweave-memory-usage-test-{}.sqlite",
        uuid::Uuid::new_v4()
    ));
    let database = asset_core::store::open_migrated_database(
        &path,
        asset_core::store::DatabasePoolProfile::Cli,
    )
    .await
    .expect("open fixture");
    let pool = database.pool();

    // 1. Initial count is 0
    let count = count_memory_usage_events_sqlx(pool, "recall_session", "session-1")
        .await
        .expect("count");
    assert_eq!(count, 0);

    // 2. Record first event
    let recorded = record_memory_usage_event_sqlx(
        pool,
        "recall_session",
        "session-1",
        "recall_turn",
        "turn-1",
        "2026-09-01T10:00:00Z",
    )
    .await
    .expect("record event");
    assert!(recorded);

    // 3. Record duplicate event with same primary key
    let duplicate = record_memory_usage_event_sqlx(
        pool,
        "recall_session",
        "session-1",
        "recall_turn",
        "turn-1",
        "2026-09-01T10:00:00Z",
    )
    .await
    .expect("record duplicate event");
    assert!(!duplicate);

    // 4. Record second event for different turn
    let second = record_memory_usage_event_sqlx(
        pool,
        "recall_session",
        "session-1",
        "recall_turn",
        "turn-2",
        "2026-09-01T10:05:00Z",
    )
    .await
    .expect("record second event");
    assert!(second);

    // 5. Check count
    let count = count_memory_usage_events_sqlx(pool, "recall_session", "session-1")
        .await
        .expect("count");
    assert_eq!(count, 2);

    // 6. Check list
    let list = list_memory_usage_events_sqlx(pool, "recall_session", "session-1")
        .await
        .expect("list");
    assert_eq!(
        list,
        vec![
            (
                "recall_turn".to_string(),
                "turn-1".to_string(),
                "2026-09-01T10:00:00Z".to_string()
            ),
            (
                "recall_turn".to_string(),
                "turn-2".to_string(),
                "2026-09-01T10:05:00Z".to_string()
            ),
        ]
    );

    drop(database);
    std::fs::remove_file(path).ok();
}
