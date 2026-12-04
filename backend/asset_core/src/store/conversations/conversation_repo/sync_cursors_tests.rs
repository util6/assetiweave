use super::*;
use crate::backend::domain::{ConversationSource, ConversationSourceKind};
use crate::backend::store::{upsert_conversation_source_sqlx, Database};
use sqlx::SqlitePool;
use uuid::Uuid;

const TENANT: &str = "default";

fn temp_db_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-sync-cursors-{label}-{}.sqlite",
        Uuid::new_v4()
    ))
}

/// 拆掉游标表之前的历史 `conversation_sources` 形状（20260627000003 + 20261028000001）。
///
/// 迁移回填用例必须和「升级前的真实库」对齐，所以这里刻意手写一份冻结的旧 DDL，
/// 而不是去引用当前迁移链——后者一旦继续演进就会让这条用例失去对照意义。
const LEGACY_SOURCES_DDL: &str = r#"
CREATE TABLE conversation_sources (
    tenant_id TEXT NOT NULL DEFAULT 'default',
    id TEXT NOT NULL,
    adapter_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    location TEXT NOT NULL,
    config_json TEXT,
    enabled INTEGER NOT NULL,
    last_synced_at TEXT,
    last_sync_status TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    synced_adapter_hash TEXT,
    synced_card_contract_version INTEGER,
    synced_payload_policy_version INTEGER,
    synced_projection_version INTEGER,
    PRIMARY KEY (tenant_id, id)
);
"#;

async fn open_legacy_fixture_pool(path: &std::path::Path) -> SqlitePool {
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .expect("open legacy fixture pool")
}

fn cursor_source(stream_key: &str, adapter_id: &str) -> ConversationSource {
    ConversationSource {
        id: stream_key.to_string(),
        adapter_id: adapter_id.to_string(),
        name: format!("fixture {stream_key}"),
        kind: ConversationSourceKind::Live,
        location: format!("~/.assetiweave/fixtures/{stream_key}"),
        config_json: None,
        enabled: true,
        last_synced_at: None,
        last_sync_status: None,
        created_at: "2026-12-01T00:00:00+00:00".to_string(),
        updated_at: "2026-12-01T00:00:00+00:00".to_string(),
    }
}

async fn seed_source(pool: &SqlitePool, source: &ConversationSource) {
    upsert_conversation_source_sqlx(pool, TENANT, source)
        .await
        .expect("seed source");
}

#[tokio::test]
async fn migration_backfills_every_cursor_field_for_both_partition_shapes() {
    let db_path = temp_db_path("backfill");
    let pool = open_legacy_fixture_pool(&db_path).await;

    sqlx::raw_sql(LEGACY_SOURCES_DDL)
        .execute(&pool)
        .await
        .expect("create legacy schema");

    // 本地适配器分区键：`<adapter_id>-live`，六个游标字段全部有值。
    sqlx::query(
        "INSERT INTO conversation_sources (
            tenant_id, id, adapter_id, name, kind, location, config_json, enabled,
            last_synced_at, last_sync_status, created_at, updated_at,
            synced_adapter_hash, synced_card_contract_version,
            synced_payload_policy_version, synced_projection_version
        ) VALUES ('default', 'codex-live', 'codex', 'Codex', 'live', '~/.codex', NULL, 1,
            '2026-12-01T10:00:00+00:00', 'completed',
            '2026-11-01T00:00:00+00:00', '2026-12-01T10:00:00+00:00',
            'hash-local', 3, 5, 7)",
    )
    .execute(&pool)
    .await
    .expect("seed local legacy source");

    // 网页账号绑定分区键：`<site_id>-<account_id>`，游标列全空、且 enabled=0。
    sqlx::query(
        "INSERT INTO conversation_sources (
            tenant_id, id, adapter_id, name, kind, location, config_json, enabled,
            last_synced_at, last_sync_status, created_at, updated_at,
            synced_adapter_hash, synced_card_contract_version,
            synced_payload_policy_version, synced_projection_version
        ) VALUES ('default', 'chatgpt-web-acc-42', 'chatgpt-web', 'ChatGPT', 'web', 'https://chatgpt.com',
            NULL, 0, NULL, NULL,
            '2026-11-02T00:00:00+00:00', '2026-12-02T08:30:00+00:00',
            NULL, NULL, NULL, NULL)",
    )
    .execute(&pool)
    .await
    .expect("seed web legacy source");

    sqlx::raw_sql(include_str!(
        "../../../../migrations/20261204000002_conversation_sync_cursors.sql"
    ))
    .execute(&pool)
    .await
    .expect("run cursor migration");

    let local = load_conversation_sync_cursor_sqlx(&pool, TENANT, "codex-live")
        .await
        .expect("load local cursor")
        .expect("local cursor backfilled");
    assert_eq!(local.adapter_id, "codex");
    assert_eq!(
        local.last_synced_at.as_deref(),
        Some("2026-12-01T10:00:00+00:00")
    );
    assert_eq!(local.last_sync_status.as_deref(), Some("completed"));
    assert_eq!(local.synced_adapter_hash.as_deref(), Some("hash-local"));
    assert_eq!(local.synced_card_contract_version, Some(3));
    assert_eq!(local.synced_payload_policy_version, Some(5));
    assert_eq!(local.synced_projection_version, Some(7));
    assert_eq!(local.updated_at, "2026-12-01T10:00:00+00:00");

    let web = load_conversation_sync_cursor_sqlx(&pool, TENANT, "chatgpt-web-acc-42")
        .await
        .expect("load web cursor")
        .expect("web cursor backfilled");
    assert_eq!(web.adapter_id, "chatgpt-web");
    assert_eq!(web.last_synced_at, None);
    assert_eq!(web.last_sync_status, None);
    assert_eq!(web.synced_adapter_hash, None);
    assert_eq!(web.synced_card_contract_version, None);
    assert_eq!(web.synced_payload_policy_version, None);
    assert_eq!(web.synced_projection_version, None);
    assert_eq!(web.updated_at, "2026-12-02T08:30:00+00:00");

    let cursor_row_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sync_cursors")
            .fetch_one(&pool)
            .await
            .expect("count cursor rows");
    assert_eq!(cursor_row_count, 2, "every legacy source row is backfilled");

    pool.close().await;
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn cursor_table_has_no_enabled_column_and_exactly_the_ticket_columns() {
    let db_path = temp_db_path("columns");
    let database = Database::open_async(&db_path)
        .await
        .expect("open migrated database");
    let pool = database.pool();

    let columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('conversation_sync_cursors')")
            .fetch_all(pool)
            .await
            .expect("read cursor table columns");

    assert_eq!(
        columns,
        vec![
            "tenant_id",
            "stream_key",
            "adapter_id",
            "last_synced_at",
            "last_sync_status",
            "synced_adapter_hash",
            "synced_card_contract_version",
            "synced_payload_policy_version",
            "synced_projection_version",
            "updated_at",
        ],
        "cursor table must carry exactly the internal cursor fields"
    );
    assert!(
        !columns.iter().any(|column| column == "enabled"),
        "the cursor carrier must not own source enable/disable semantics"
    );

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn cursor_writes_compose_without_clobbering_and_mirror_legacy_columns() {
    let db_path = temp_db_path("compose");
    let database = Database::open_async(&db_path)
        .await
        .expect("open migrated database");
    let pool = database.pool();
    seed_source(pool, &cursor_source("codex-live", "codex")).await;

    let mut tx = crate::backend::store::begin_immediate(pool)
        .await
        .expect("begin watermark tx");
    record_conversation_sync_watermark_sqlx_tx(
        &mut tx,
        TENANT,
        "codex-live",
        "codex",
        "2026-12-03T09:00:00+00:00",
        "completed",
    )
    .await
    .expect("record watermark");
    tx.commit().await.expect("commit watermark");

    let cursor = load_conversation_sync_cursor_sqlx(pool, TENANT, "codex-live")
        .await
        .expect("load cursor")
        .expect("cursor created by watermark");
    assert_eq!(
        cursor.last_synced_at.as_deref(),
        Some("2026-12-03T09:00:00+00:00")
    );
    assert_eq!(cursor.last_sync_status.as_deref(), Some("completed"));
    assert_eq!(
        cursor.synced_adapter_hash, None,
        "a watermark write must not invent a parse contract"
    );
    assert_eq!(cursor.adapter_id, "codex");

    stamp_conversation_sync_contract_sqlx(
        pool,
        TENANT,
        "codex-live",
        "codex",
        Some("hash-a"),
        Some(2),
        4,
        Some(6),
    )
    .await
    .expect("stamp contract");

    let cursor = load_conversation_sync_cursor_sqlx(pool, TENANT, "codex-live")
        .await
        .expect("reload cursor")
        .expect("cursor exists");
    assert_eq!(
        cursor.last_synced_at.as_deref(),
        Some("2026-12-03T09:00:00+00:00"),
        "contract stamping must preserve the watermark"
    );
    assert_eq!(cursor.last_sync_status.as_deref(), Some("completed"));
    assert_eq!(cursor.synced_adapter_hash.as_deref(), Some("hash-a"));
    assert_eq!(cursor.synced_card_contract_version, Some(2));
    assert_eq!(cursor.synced_payload_policy_version, Some(4));
    assert_eq!(cursor.synced_projection_version, Some(6));

    // expand 半步：旧表列仍是 UI / legacy 迁移路径的读取面，必须保持同步。
    #[derive(sqlx::FromRow)]
    struct LegacyMirrorRow {
        last_synced_at: Option<String>,
        last_sync_status: Option<String>,
        synced_adapter_hash: Option<String>,
        synced_card_contract_version: Option<i64>,
        synced_payload_policy_version: Option<i64>,
        synced_projection_version: Option<i64>,
    }
    let legacy: LegacyMirrorRow = sqlx::query_as(
        "SELECT last_synced_at, last_sync_status, synced_adapter_hash,
                    synced_card_contract_version, synced_payload_policy_version,
                    synced_projection_version
             FROM conversation_sources WHERE tenant_id = ?1 AND id = ?2",
    )
    .bind(TENANT)
    .bind("codex-live")
    .fetch_one(pool)
    .await
    .expect("read mirrored legacy columns");
    assert_eq!(
        legacy.last_synced_at.as_deref(),
        Some("2026-12-03T09:00:00+00:00")
    );
    assert_eq!(legacy.last_sync_status.as_deref(), Some("completed"));
    assert_eq!(legacy.synced_adapter_hash.as_deref(), Some("hash-a"));
    assert_eq!(legacy.synced_card_contract_version, Some(2));
    assert_eq!(legacy.synced_payload_policy_version, Some(4));
    assert_eq!(legacy.synced_projection_version, Some(6));

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}
