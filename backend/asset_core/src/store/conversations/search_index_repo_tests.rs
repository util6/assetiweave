use super::*;
use crate::backend::store::Database;
use std::path::PathBuf;
use uuid::Uuid;

const TENANT_ID: &str = "default";

#[tokio::test]
async fn conversation_search_state_tracks_revision_and_writer_lease() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let initial = load_or_create_conversation_search_index_state_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("load initial state");
    assert_eq!(initial.health, ConversationSearchIndexHealth::Missing);
    assert_eq!(initial.source_revision, 0);
    assert_eq!(initial.indexed_revision, None);
    assert!(initial.is_compatible());
    let mut previous_schema = initial.clone();
    previous_schema.schema_version = CONVERSATION_SEARCH_SCHEMA_VERSION - 1;
    assert!(!previous_schema.is_compatible());

    let revision = bump_conversation_search_source_revision_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("bump revision");
    assert_eq!(revision, 1);

    assert!(try_acquire_conversation_search_writer_lease_sqlx(
        database.pool(),
        TENANT_ID,
        "desktop",
        "2026-07-22T10:00:00Z",
        "2026-07-22T10:05:00Z",
    )
    .await
    .expect("acquire lease"));
    assert!(!try_acquire_conversation_search_writer_lease_sqlx(
        database.pool(),
        TENANT_ID,
        "cli",
        "2026-07-22T10:01:00Z",
        "2026-07-22T10:06:00Z",
    )
    .await
    .expect("fail overlapping lease"));
    assert!(try_acquire_conversation_search_writer_lease_sqlx(
        database.pool(),
        TENANT_ID,
        "cli",
        "2026-07-22T10:06:00Z",
        "2026-07-22T10:11:00Z",
    )
    .await
    .expect("acquire subsequent lease"));

    let state = load_or_create_conversation_search_index_state_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("load state");
    assert_eq!(state.source_revision, 1);
    assert_eq!(state.lease_owner.as_deref(), Some("cli"));

    sqlx::query(
        "UPDATE conversation_search_index_state SET schema_version = ?1 WHERE tenant_id = ?2",
    )
    .bind(CONVERSATION_SEARCH_SCHEMA_VERSION - 1)
    .bind(TENANT_ID)
    .execute(database.pool())
    .await
    .expect("update schema version");
    assert!(complete_conversation_search_index_rebuild_sqlx(
        database.pool(),
        TENANT_ID,
        revision,
        "generation-upgraded",
        12,
        4096,
    )
    .await
    .expect("complete rebuild"));
    let rebuilt = load_or_create_conversation_search_index_state_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("load rebuilt state");
    assert!(rebuilt.is_compatible());
    assert_eq!(rebuilt.health, ConversationSearchIndexHealth::Ready);
    assert_eq!(
        rebuilt.active_generation.as_deref(),
        Some("generation-upgraded")
    );

    drop(database);
    let _ = std::fs::remove_file(db_path);
}

/// 迁移前的 `conversation_search_index_state` 结构（20260722000001 + 20261111000001）。
///
/// 这里刻意复制历史迁移的列定义，作为「存量库」的独立事实源，而不是从当前 schema 反推。
const LEGACY_STATE_SCHEMA: &str = r#"
CREATE TABLE tenants (id TEXT PRIMARY KEY);
CREATE TABLE conversation_search_index_state (
    tenant_id TEXT PRIMARY KEY REFERENCES tenants(id) ON DELETE CASCADE,
    index_instance_id TEXT NOT NULL,
    schema_version INTEGER NOT NULL,
    tokenizer_version TEXT NOT NULL,
    source_revision INTEGER NOT NULL DEFAULT 0,
    indexed_revision INTEGER,
    active_generation TEXT,
    health TEXT NOT NULL DEFAULT 'missing'
        CHECK (health IN ('missing', 'ready', 'stale', 'failed', 'disabled')),
    document_count INTEGER NOT NULL DEFAULT 0,
    size_bytes INTEGER NOT NULL DEFAULT 0,
    last_built_at TEXT,
    last_error TEXT,
    lease_owner TEXT,
    lease_expires_at TEXT,
    updated_at TEXT NOT NULL,
    corpus_policy_version INTEGER NOT NULL DEFAULT 0
);
"#;

#[test]
fn disk_metrics_migration_backfills_active_size_bytes_from_size_bytes() {
    let connection = rusqlite::Connection::open_in_memory().expect("open in-memory database");
    connection
        .execute_batch(LEGACY_STATE_SCHEMA)
        .expect("create legacy state table");
    connection
        .execute("INSERT INTO tenants (id) VALUES ('default')", [])
        .expect("insert legacy tenant");
    connection
        .execute(
            "INSERT INTO conversation_search_index_state \
             (tenant_id, index_instance_id, schema_version, tokenizer_version, health, \
              document_count, size_bytes, updated_at) \
             VALUES ('default', 'instance', 5, 'tantivy', 'ready', 12, 4096, '2026-11-01T00:00:00Z')",
            [],
        )
        .expect("insert legacy row");

    connection
        .execute_batch(include_str!(
            "../../../migrations/20261121000001_conversation_search_index_disk_metrics.sql"
        ))
        .expect("apply disk metrics migration");

    let (active_size_bytes, total_disk_bytes, orphan_generation_count, size_bytes): (
        i64,
        i64,
        i64,
        i64,
    ) = connection
        .query_row(
            "SELECT active_size_bytes, total_disk_bytes, orphan_generation_count, size_bytes \
             FROM conversation_search_index_state WHERE tenant_id = 'default'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .expect("read migrated row");

    assert_eq!(active_size_bytes, 4096);
    assert_eq!(size_bytes, 4096);
    assert_eq!(total_disk_bytes, 0);
    assert_eq!(orphan_generation_count, 0);
}

#[tokio::test]
async fn disk_metrics_round_trip_and_keep_size_bytes_alias() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let initial = load_or_create_conversation_search_index_state_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("load initial state");
    assert_eq!(initial.active_size_bytes, 0);
    assert_eq!(initial.total_disk_bytes, 0);
    assert_eq!(initial.orphan_generation_count, 0);

    update_conversation_search_index_disk_metrics_sqlx(database.pool(), TENANT_ID, 1024, 8192, 2)
        .await
        .expect("update disk metrics");

    let state = load_or_create_conversation_search_index_state_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("reload state");
    assert_eq!(state.active_size_bytes, 1024);
    assert_eq!(state.total_disk_bytes, 8192);
    assert_eq!(state.orphan_generation_count, 2);
    // `size_bytes` 是活跃代体积的兼容别名，必须跟随新口径同步。
    assert_eq!(state.size_bytes, 1024);

    // 第二次写入（回收孤儿代之后）必须覆盖旧值，而不是停止更新。
    update_conversation_search_index_disk_metrics_sqlx(database.pool(), TENANT_ID, 1536, 1536, 0)
        .await
        .expect("refresh disk metrics");
    let refreshed = load_or_create_conversation_search_index_state_sqlx(database.pool(), TENANT_ID)
        .await
        .expect("reload refreshed state");
    assert_eq!(refreshed.active_size_bytes, 1536);
    assert_eq!(refreshed.total_disk_bytes, 1536);
    assert_eq!(refreshed.orphan_generation_count, 0);
    assert_eq!(refreshed.size_bytes, 1536);

    drop(database);
    let _ = std::fs::remove_file(db_path);
}

fn temporary_database_path() -> PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-conversation-search-state-{}.sqlite",
        Uuid::new_v4()
    ))
}

pub async fn bump_conversation_search_source_revision_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<i64> {
    load_or_create_conversation_search_index_state_sqlx(pool, tenant_id).await?;
    let revision = sqlx::query_scalar::<_, i64>(
        r#"
        UPDATE conversation_search_index_state
        SET source_revision = source_revision + 1,
            health = CASE WHEN health = 'ready' THEN 'stale' ELSE health END,
            updated_at = ?1
        WHERE tenant_id = ?2
        RETURNING source_revision
        "#,
    )
    .bind(Utc::now().to_rfc3339())
    .bind(tenant_id)
    .fetch_one(pool)
    .await?;
    Ok(revision)
}

pub async fn complete_conversation_search_index_rebuild_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    expected_revision: i64,
    generation: &str,
    document_count: i64,
    size_bytes: i64,
) -> StoreResult<bool> {
    complete_conversation_search_index_rebuild_with_offset_sqlx(
        pool,
        tenant_id,
        expected_revision,
        generation,
        document_count,
        size_bytes,
        None,
    )
    .await
}
