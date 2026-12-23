#![allow(clippy::disallowed_methods)]
//! Conversation schema/marker migration tests moved from `asset_core` during
//! T14: these assertions depend on `ConversationsMigrationHook`, so the owning
//! slice crate hosts them.

use asset_core::db::{DatabasePoolProfile, StoreResult};
use conversations::ConversationsMigrationHook;
use rusqlite::Connection;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use uuid::Uuid;

fn temp_database_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-sqlx-{label}-{}.sqlite",
        Uuid::new_v4()
    ))
}

fn cleanup_database(db_path: &Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

async fn open_migrated_pool(db_path: &Path) -> StoreResult<SqlitePool> {
    asset_core::db::open_migrated_pool_with_hooks(
        db_path,
        &[&ConversationsMigrationHook::default()],
    )
    .await
}

async fn open_db_with_hook(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<asset_core::db::Database> {
    asset_core::db::open_migrated_database_with_hooks(
        db_path,
        profile,
        &[&ConversationsMigrationHook::default()],
    )
    .await
}

fn temp_db_path(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("assetiweave-db-pool-{label}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir.join("app.db")
}

fn cleanup_db(db_path: &Path) {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::remove_dir_all(parent);
    }
}

async fn pragma_i64(conn: &mut sqlx::SqliteConnection, name: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("PRAGMA {name}")))
        .fetch_one(conn)
        .await
        .unwrap_or_else(|e| panic!("PRAGMA {name}: {e}"))
}

#[tokio::test]
async fn conversation_question_contract_contains_only_stable_metadata() {
    let db_path = temp_database_path("conversation-question-contract");
    open_migrated_pool(&db_path)
        .await
        .expect("run migrations")
        .close()
        .await;

    let conn = Connection::open(&db_path).expect("open migrated database");
    for table in [
        "conversation_questions",
        "conversation_question_turns",
        "conversation_question_turn_audits",
        "web_record_questions",
        "web_record_question_turns",
        "conversation_question_redirects",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .expect("query dropped table");
        assert_eq!(count, 0, "{table} must not exist in converged schema");
    }
    let expected_web_turn_cols = vec![
        "session_id",
        "turn_index",
        "id_key",
        "parent_turn_idx",
        "prompt_kind",
        "prompt_tag",
        "turn_kind",
        "agent_role",
        "title",
        "started_at",
        "ended_at",
        "imported_at",
        "model",
        "qa_chars",
        "detail_chars",
        "cards_count",
        "activity_flags",
        "answer_part_idx",
        "content_hash",
    ];
    let mut expected_session_turn_cols = expected_web_turn_cols[..13].to_vec();
    expected_session_turn_cols.push("usage_json");
    expected_session_turn_cols.extend_from_slice(&expected_web_turn_cols[13..]);
    for (table, expected_turn_cols) in [
        ("conversation_turns", expected_session_turn_cols),
        ("web_record_turns", expected_web_turn_cols),
    ] {
        let columns = conn
            .prepare(&format!(
                "SELECT name FROM pragma_table_info('{table}') ORDER BY cid"
            ))
            .expect("prepare turn columns")
            .query_map([], |row| row.get::<_, String>(0))
            .expect("query turn columns")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect turn columns");
        assert_eq!(
            columns.len(),
            expected_turn_cols.len(),
            "{table} 列数必须与终态一致"
        );
        assert_eq!(
            columns, expected_turn_cols,
            "{table} 列名与顺序必须严格与终态一致"
        );
        assert!(!columns.contains(&"id".to_string()));
        assert!(!columns.contains(&"prompt".to_string()));
        assert!(!columns.contains(&"process".to_string()));
        assert!(!columns.contains(&"response".to_string()));
        assert!(!columns.contains(&"parent_turn_id".to_string()));
        assert!(!columns.contains(&"question_id".to_string()));
        assert!(!columns.contains(&"question_origin".to_string()));
        assert!(!columns.contains(&"external_id".to_string()));
        assert!(!columns.contains(&"fingerprint".to_string()));
        assert!(!columns.contains(&"missing".to_string()));
    }
    let index_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN (
                'idx_conversation_turns_tenant_session_question',
                'idx_conversation_turns_tenant_question',
                'idx_web_record_turns_tenant_session_question',
                'idx_web_record_turns_tenant_question'
            )",
            [],
            |row| row.get(0),
        )
        .expect("query question indexes");
    assert_eq!(index_count, 0, "所有旧版 question 相关索引必须已全部清除");

    // #492：旧 session/usage 索引随 WITHOUT ROWID 聚簇主键与 started_at 部分索引收敛而退役。
    let retired_idx_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN (
                'idx_conversation_turns_session',
                'idx_web_record_turns_session',
                'idx_conversation_turns_usage'
            )",
            [],
            |row| row.get(0),
        )
        .expect("query retired indexes");
    assert_eq!(retired_idx_count, 0, "旧轮次表索引必须已随 #492 退役");

    let usage_index_sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_conversation_turns_started_at'",
            [],
            |row| row.get(0),
        )
        .expect("usage partial started_at index must exist");
    assert!(
        usage_index_sql.contains("conversation_turns"),
        "started_at 索引必须建在 conversation_turns 上: {usage_index_sql}"
    );
    assert!(
        usage_index_sql
            .to_ascii_uppercase()
            .contains("WHERE USAGE_JSON IS NOT NULL"),
        "started_at 索引必须是 usage_json IS NOT NULL 的部分索引: {usage_index_sql}"
    );

    cleanup_database(&db_path);
}

#[tokio::test]
async fn fresh_database_enables_incremental_auto_vacuum_and_one_time_markers() {
    let db_path = temp_db_path("auto-vacuum-markers");
    let db = open_db_with_hook(&db_path, DatabasePoolProfile::Cli)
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
async fn reopen_after_new_session_sync_short_circuits_all_startup_markers_with_zero_writes() {
    let db_path = temp_db_path("markers-short-circuit");
    let db = open_db_with_hook(&db_path, DatabasePoolProfile::Cli)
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
    let new_sid: [u8; 16] = [0x11; 16];
    let new_tail: [u8; 16] = [0x22; 16];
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
    let watcher = asset_core::db::connect_read_pool(&db_path, DatabasePoolProfile::Cli)
        .await
        .expect("open watcher");
    let mut wconn = watcher.acquire().await.expect("acquire watcher");
    let dv_before = pragma_i64(&mut wconn, "data_version").await;

    db.read_pool().close().await;
    db.write_pool().expect("write pool").close().await;

    let reopened = open_db_with_hook(&db_path, DatabasePoolProfile::Cli)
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
