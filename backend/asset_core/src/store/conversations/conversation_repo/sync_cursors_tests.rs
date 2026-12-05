use super::*;
use crate::backend::domain::conversations::ConversationRecordKind;
use crate::backend::domain::{
    ConversationSourceKind, ConversationStream, ConversationSyncMode, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use crate::backend::store::{
    import_conversation_sessions_advanced_sqlx, load_conversation_session_versions_sqlx,
    upsert_conversation_stream_sqlx, Database,
};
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

fn cursor_source(stream_key: &str, adapter_id: &str) -> ConversationStream {
    ConversationStream {
        id: stream_key.to_string(),
        adapter_id: adapter_id.to_string(),
        name: format!("fixture {stream_key}"),
        kind: ConversationSourceKind::Live,
        location: format!("~/.assetiweave/fixtures/{stream_key}"),
        config_json: None,
        created_at: "2026-12-01T00:00:00+00:00".to_string(),
        updated_at: "2026-12-01T00:00:00+00:00".to_string(),
    }
}

fn session_fixture(external_id: &str) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some("Cursor fixture".to_string()),
        project_path: Some("/tmp/cursor-fixture-project".to_string()),
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: Some("fp-1".to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("t1".to_string()),
            turn_index: 0,
            prompt: "hello".to_string(),
            parts: vec![NormalizedConversationPart {
                role: crate::backend::domain::ConversationPartRole::Assistant,
                kind: crate::backend::domain::ConversationPartKind::Text,
                text: Some("hi".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

async fn import_once(
    pool: &SqlitePool,
    source: &ConversationStream,
    mode: ConversationSyncMode,
    projection_version: Option<u32>,
    adapter_hash: Option<&str>,
) -> crate::backend::store::ConversationImportResult {
    import_conversation_sessions_advanced_sqlx(
        pool,
        TENANT,
        source,
        &[session_fixture("session-1")],
        None,
        Vec::new(),
        Vec::new(),
        adapter_hash,
        Some(2),
        4,
        projection_version,
        mode,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("import sessions")
}

async fn seed_source(pool: &SqlitePool, source: &ConversationStream) {
    upsert_conversation_stream_sqlx(pool, TENANT, source)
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
async fn cursor_writes_compose_without_clobbering() {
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
        ConversationStreamRef::new(TENANT, "codex-live", "codex"),
        ConversationSyncContract {
            adapter_content_hash: Some("hash-a"),
            card_contract_version: Some(2),
            payload_policy_version: 4,
            projection_version: Some(6),
        },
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

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn incremental_sync_after_migration_imports_no_duplicates_for_both_partition_shapes() {
    let db_path = temp_db_path("no-duplicates");
    let database = Database::open_async(&db_path)
        .await
        .expect("open migrated database");
    let pool = database.pool();

    for (stream_key, adapter_id) in [
        ("codex-live", "codex"),
        ("chatgpt-web-acc-42", "chatgpt-web"),
    ] {
        let source = cursor_source(stream_key, adapter_id);
        seed_source(pool, &source).await;

        let first = import_once(
            pool,
            &source,
            ConversationSyncMode::Incremental,
            Some(6),
            Some("hash-a"),
        )
        .await;
        assert_eq!(first.changed_session_count, 1, "{stream_key}: first import");
        assert_eq!(first.skipped_session_count, 0, "{stream_key}: first import");

        let second = import_once(
            pool,
            &source,
            ConversationSyncMode::Incremental,
            Some(6),
            Some("hash-a"),
        )
        .await;
        assert_eq!(
            second.changed_session_count, 0,
            "{stream_key}: unchanged source must not re-import"
        );
        assert_eq!(
            second.skipped_session_count, 1,
            "{stream_key}: unchanged source must be skipped, not reparsed"
        );

        let rows: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM conversation_sessions WHERE tenant_id = ?1 AND source_id = ?2",
        )
        .bind(TENANT)
        .bind(stream_key)
        .fetch_one(pool)
        .await
        .expect("count sessions");
        assert_eq!(rows, 1, "{stream_key}: incremental sync duplicates nothing");

        let cursor = load_conversation_sync_cursor_sqlx(pool, TENANT, stream_key)
            .await
            .expect("load cursor")
            .expect("sync completed stamps a cursor");
        assert_eq!(cursor.adapter_id, adapter_id);
        assert_eq!(cursor.synced_adapter_hash.as_deref(), Some("hash-a"));
        assert_eq!(cursor.synced_projection_version, Some(6));
        assert!(cursor.last_synced_at.is_some());
    }

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn reparse_decisions_are_driven_by_the_cursor_table() {
    let db_path = temp_db_path("reparse");
    let database = Database::open_async(&db_path)
        .await
        .expect("open migrated database");
    let pool = database.pool();
    let source = cursor_source("codex-live", "codex");
    seed_source(pool, &source).await;
    import_once(
        pool,
        &source,
        ConversationSyncMode::Incremental,
        Some(6),
        Some("hash-a"),
    )
    .await;

    // 1) 仅脚本字节 Hash 变化（未升级语义版本）：不触发重解析，水位保留。
    let known = load_conversation_session_versions_sqlx(
        pool,
        TENANT,
        "codex-live",
        ConversationRecordKind::Session,
        Some("hash-b"),
        Some(2),
        4,
        Some(6),
    )
    .await
    .expect("load known versions");
    assert_eq!(
        known.len(),
        1,
        "hash-only drift must preserve session watermarks"
    );

    let hash_drift = import_once(
        pool,
        &source,
        ConversationSyncMode::Incremental,
        Some(6),
        Some("hash-b"),
    )
    .await;
    assert_eq!(
        hash_drift.changed_session_count, 0,
        "hash-only drift must not reparse stored sessions"
    );
    assert_eq!(hash_drift.skipped_session_count, 1);
    let cursor = load_conversation_sync_cursor_sqlx(pool, TENANT, "codex-live")
        .await
        .expect("load cursor")
        .expect("cursor exists");
    assert_eq!(
        cursor.synced_adapter_hash.as_deref(),
        Some("hash-b"),
        "the audit watermark still advances to the new content hash"
    );

    // 2) 语义契约版本上移（projection 6 -> 7）：整源重解析。
    let known = load_conversation_session_versions_sqlx(
        pool,
        TENANT,
        "codex-live",
        ConversationRecordKind::Session,
        Some("hash-b"),
        Some(2),
        4,
        Some(7),
    )
    .await
    .expect("load known versions after contract bump");
    assert!(
        known.is_empty(),
        "a semantic contract bump must degrade the diff to a full reparse"
    );

    let reparse = import_once(
        pool,
        &source,
        ConversationSyncMode::Incremental,
        Some(7),
        Some("hash-b"),
    )
    .await;
    assert_eq!(
        reparse.changed_session_count, 1,
        "a semantic contract bump must reparse the stored session"
    );
    assert_eq!(reparse.skipped_session_count, 0);

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}

#[tokio::test]
async fn drifted_cursor_forces_reparse() {
    let db_path = temp_db_path("legacy-ignored");
    let database = Database::open_async(&db_path)
        .await
        .expect("open migrated database");
    let pool = database.pool();
    let source = cursor_source("codex-live", "codex");
    seed_source(pool, &source).await;
    import_once(
        pool,
        &source,
        ConversationSyncMode::Incremental,
        Some(6),
        Some("hash-a"),
    )
    .await;

    // 游标契约漂移：以游标表为准，必须触发重解析。
    sqlx::query(
        "UPDATE conversation_sync_cursors SET synced_projection_version = 999
         WHERE tenant_id = ?1 AND stream_key = ?2",
    )
    .bind(TENANT)
    .bind("codex-live")
    .execute(pool)
    .await
    .expect("drift cursor");

    let reparsed = import_once(
        pool,
        &source,
        ConversationSyncMode::Incremental,
        Some(6),
        Some("hash-a"),
    )
    .await;
    assert_eq!(
        reparsed.changed_session_count, 1,
        "a drifted cursor, not the legacy column, must force the reparse"
    );

    drop(database);
    let _ = std::fs::remove_file(&db_path);
}

/// #351 contract 半步：DROP conversation_sources 必须只动身份表，
/// 数据流身份（id/location）与历史会话行数 100% 保留，游标行不受影响。
#[tokio::test]
async fn drop_migration_removes_table_but_preserves_streams_history_and_cursors() {
    let db_path = temp_db_path("drop-351");
    let pool = open_legacy_fixture_pool(&db_path).await;

    sqlx::raw_sql(LEGACY_SOURCES_DDL)
        .execute(&pool)
        .await
        .expect("create frozen legacy source table");
    sqlx::raw_sql(
        r#"
        CREATE TABLE conversation_sessions (
            tenant_id TEXT NOT NULL,
            id TEXT NOT NULL,
            source_id TEXT NOT NULL,
            PRIMARY KEY (tenant_id, id)
        );
        INSERT INTO conversation_sessions (tenant_id, id, source_id)
            VALUES ('default', 'session-a', 'codex-live'),
                   ('default', 'session-b', 'codex-live');
        CREATE TABLE conversation_sync_cursors (
            tenant_id TEXT NOT NULL,
            stream_key TEXT NOT NULL,
            adapter_id TEXT NOT NULL,
            last_synced_at TEXT,
            last_sync_status TEXT,
            synced_adapter_hash TEXT,
            synced_card_contract_version INTEGER,
            synced_payload_policy_version INTEGER,
            synced_projection_version INTEGER,
            updated_at TEXT NOT NULL,
            PRIMARY KEY (tenant_id, stream_key)
        );
        INSERT INTO conversation_sync_cursors (
            tenant_id, stream_key, adapter_id, last_synced_at, last_sync_status, updated_at
        ) VALUES ('default', 'codex-live', 'codex', '2026-12-01T00:00:00Z', 'completed', '2026-12-01T00:00:00Z');
        INSERT INTO conversation_sources (
            tenant_id, id, adapter_id, name, kind, location, config_json, enabled,
            last_synced_at, last_sync_status, created_at, updated_at,
            synced_adapter_hash, synced_card_contract_version,
            synced_payload_policy_version, synced_projection_version
        ) VALUES ('default', 'codex-live', 'codex', 'Codex', 'live', '~/.codex', NULL, 1,
            '2026-12-01T00:00:00Z', 'completed',
            '2026-11-01T00:00:00Z', '2026-12-01T00:00:00Z', 'hash', 1, 2, 3);
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed legacy sources + history + cursors");

    sqlx::raw_sql(include_str!(
        "../../../../migrations/20261205000002_drop_conversation_sources.sql"
    ))
    .execute(&pool)
    .await
    .expect("run #351 drop migration");

    let legacy_table_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='conversation_sources'",
    )
    .fetch_one(&pool)
    .await
    .expect("count legacy table");
    assert_eq!(legacy_table_count, 0, "conversation_sources must be gone");

    let location: String =
        sqlx::query_scalar("SELECT location FROM conversation_streams WHERE id = 'codex-live'")
            .fetch_one(&pool)
            .await
            .expect("stream identity preserved");
    assert_eq!(location, "~/.codex", "stream location must be carried over");

    let session_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions")
        .fetch_one(&pool)
        .await
        .expect("count history rows");
    assert_eq!(session_count, 2, "history rows must be untouched");

    let cursor_status: String = sqlx::query_scalar(
        "SELECT last_sync_status FROM conversation_sync_cursors WHERE stream_key = 'codex-live'",
    )
    .fetch_one(&pool)
    .await
    .expect("cursor preserved");
    assert_eq!(cursor_status, "completed", "cursors must survive the drop");

    drop(pool);
    let _ = std::fs::remove_file(&db_path);
}
