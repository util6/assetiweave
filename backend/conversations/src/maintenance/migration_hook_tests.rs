use super::ConversationsMigrationHook;
#[allow(unused_imports)]
use asset_core::db::{
    open_migrated_database_with_hooks, open_migrated_pool_with_hooks, Database,
    DatabasePoolProfile, StoreError, StoreResult,
};
use rusqlite::Connection;
#[allow(unused_imports)]
use sqlx::{Row, SqlitePool};
use std::path::{Path, PathBuf};
use uuid::Uuid;

async fn open_migrated_pool_native(db_path: &Path) -> StoreResult<SqlitePool> {
    open_migrated_pool_with_hooks(db_path, &[&ConversationsMigrationHook::default()]).await
}

async fn open_migrated_database(
    db_path: &Path,
    profile: DatabasePoolProfile,
) -> StoreResult<asset_core::db::Database> {
    open_migrated_database_with_hooks(db_path, profile, &[&ConversationsMigrationHook::default()])
        .await
}

async fn migrate_database(db_path: &Path) -> StoreResult<()> {
    let pool = open_migrated_pool_native(db_path).await?;
    pool.close().await;
    Ok(())
}

fn temp_database_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-db-migration-hook-{label}-{}.sqlite",
        Uuid::new_v4()
    ))
}

fn cleanup_database(db_path: &Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

#[tokio::test]
async fn migrations_rebuild_representative_legacy_question_rows_and_audit_snapshots() {
    let db_path = temp_database_path("conversation-question-legacy-rebuild");
    let pre_pool = crate::test_support::open_pre_492_pool(&db_path)
        .await
        .expect("open pre-492 database");
    pre_pool.close().await;

    let conn = Connection::open(&db_path).expect("open pre-492 database");
    // 只保留业务事实：FTS 相关对象已由前向迁移删除，不再有可重建的遗留索引。
    conn.execute_batch(
        r#"
            INSERT INTO conversation_sessions (
                id, source_id, adapter_id, external_id, title, project_path,
                started_at, updated_at, source_locator, source_fingerprint, missing,
                created_at, imported_at
            ) VALUES (
                'part-index-session', 'part-index-source', 'part-index-adapter',
                'part-index-external', 'Part index session', '/tmp/part-index',
                '2026-10-23T00:00:00Z', '2026-10-23T00:00:00Z', NULL, NULL, 0,
                '2026-10-23T00:00:00Z', '2026-10-23T00:00:00Z'
            );
            INSERT INTO conversation_turns (
                id, session_id, turn_index, prompt,
                started_at, ended_at, imported_at
            ) VALUES (
                'part-index-turn', 'part-index-session', 0,
                'Part index question', '2026-10-23T00:00:00Z', NULL, '2026-10-23T00:00:00Z'
            );
            INSERT INTO conversation_parts (
                turn_id, part_index, id_key, kind, content
            ) VALUES
                ('part-index-turn', 0, x'0000000000000001', 'answer',
                 'answer body that used to be indexed'),
                ('part-index-turn', 1, x'0000000000000002', 'process',
                 'fatal: unable to access remote repository');

            INSERT INTO web_record_sessions (
                id, source_id, adapter_id, external_id, title,
                started_at, updated_at, source_locator, source_fingerprint, missing,
                created_at, imported_at
            ) VALUES (
                'part-index-web-session', 'part-index-source', 'part-index-adapter',
                'part-index-web-external', 'Part index web session', NULL, NULL, NULL, NULL, 0,
                '2026-10-23T00:00:00Z', '2026-10-23T00:00:00Z'
            );
            INSERT INTO web_record_turns (
                id, session_id, turn_index, prompt,
                started_at, ended_at, imported_at
            ) VALUES (
                'part-index-web-turn', 'part-index-web-session',
                0, 'Part index web question', '2026-10-23T00:00:00Z', NULL,
                '2026-10-23T00:00:00Z'
            );
            INSERT INTO web_record_parts (
                turn_id, part_index, id_key, kind, content
            ) VALUES (
                'part-index-web-turn', 0, x'0000000000000003', 'process',
                'web runner crashed with SIGSEGV'
            );
            "#,
    )
    .expect("seed conversation facts");
    drop(conn);

    migrate_database(&db_path)
        .await
        .expect("apply pending migrations");

    let conn = Connection::open(&db_path).expect("open migrated database");
    let legacy_table_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'conversation_question_fts'",
            [],
            |row| row.get(0),
        )
        .expect("query legacy question index");
    let fts_object_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name LIKE 'conversation_part_fts%'",
            [],
            |row| row.get(0),
        )
        .expect("query fts objects");
    let fts_state_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master \
             WHERE name IN ('conversation_part_index_state', 'conversation_search_doc_row')",
            [],
            |row| row.get(0),
        )
        .expect("query fts helper tables");
    let conversation_turn_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM conversation_turns", [], |row| {
            row.get(0)
        })
        .expect("count conversation turns");
    let web_turn_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM web_record_turns", [], |row| {
            row.get(0)
        })
        .expect("count web record turns");
    let conversation_doc_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM conversation_turn_docs", [], |row| {
            row.get(0)
        })
        .expect("count conversation turn docs");
    let web_doc_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM web_record_turn_docs", [], |row| {
            row.get(0)
        })
        .expect("count web record turn docs");
    drop(conn);

    assert_eq!(legacy_table_count, 0, "旧问题级索引必须退役");
    assert_eq!(
        fts_object_count, 0,
        "会话级 FTS5 主表与 shadow tables 必须全部删除"
    );
    assert_eq!(
        fts_state_count, 0,
        "FTS 专属状态表与 rowid 映射表必须一并删除"
    );
    assert_eq!(
        (conversation_turn_count, conversation_doc_count),
        (1, 1),
        "收敛迁移不得丢失对话事实"
    );
    assert_eq!(
        (web_turn_count, web_doc_count),
        (1, 1),
        "web 记录事实同样保留"
    );

    cleanup_database(&db_path);
}

#[tokio::test]
async fn acceptance_spec_104_sync_and_detail_latency_benchmark() {
    let db_path = temp_database_path("acceptance-latency-benchmark");
    migrate_database(&db_path).await.expect("migrate database");

    let conn = Connection::open(&db_path).expect("open database");

    conn.execute(
        "INSERT INTO conversation_adapters (id, name, kind, version, enabled, trust_state, capabilities, input_kinds, created_at, updated_at) 
         VALUES ('adp-bench', 'Bench Adapter', 'cli', '1.0.0', 1, 'trusted', '[]', '[]', '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z')",
        [],
    ).expect("insert adapter");

    conn.execute(
        "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, created_at, updated_at) 
         VALUES ('src-bench', 'adp-bench', 'bench-src', 'cli', '/path/bench', '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z')",
        [],
    ).expect("insert source");

    // 基准测试：批量插入 50 个 Session，每个 Session 10 个 Turn，每个 Turn 4 个 Part
    let total_sessions = 50;
    let turns_per_session = 10;
    let parts_per_turn = 4;

    let sync_start = std::time::Instant::now();
    conn.execute_batch("BEGIN TRANSACTION;").expect("begin tx");

    for s in 0..total_sessions {
        let external_id = format!("bench-session-{s:03}");
        let (sid_bytes, sid_tail) =
            crate::model::id::derive_session_id_parts("src-bench", &external_id);
        conn.execute(
            "INSERT INTO conversation_sessions (session_id, id_hash_tail, source_id, adapter_id, external_id, title, missing, created_at, imported_at) 
             VALUES (?1, ?2, 'src-bench', 'adp-bench', ?3, 'Benchmark Session', 0, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z')",
            rusqlite::params![sid_bytes.as_slice(), sid_tail.as_slice(), &external_id],
        ).expect("insert session");

        for t in 0..turns_per_session {
            let id_key = (t as u64).to_be_bytes();
            let content_hash = [s as u8; 32];
            conn.execute(
                "INSERT INTO conversation_turns (session_id, turn_index, id_key, started_at, imported_at, content_hash) 
                 VALUES (?1, ?2, ?3, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z', ?4)",
                rusqlite::params![sid_bytes.as_slice(), t as i64, id_key.as_slice(), content_hash.as_slice()],
            ).expect("insert turn");

            conn.execute(
                "INSERT INTO conversation_turn_qa (session_id, turn_index, codec, qa_blob) 
                 VALUES (?1, ?2, 0, X'7B2270223A22757365722070726F6D7074227D')",
                rusqlite::params![sid_bytes.as_slice(), t as i64],
            )
            .expect("insert turn qa");

            for p in 0..parts_per_turn {
                let pk = ((s * 1000 + t * 10 + p) as u64).to_be_bytes();
                conn.execute(
                    "INSERT INTO conversation_part_index (id_key, session_id, turn_index, part_index) 
                     VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![pk.as_slice(), sid_bytes.as_slice(), t as i64, p as i64],
                ).expect("insert part index");
            }
        }
    }
    conn.execute_batch("COMMIT;").expect("commit tx");
    let sync_elapsed = sync_start.elapsed();

    // 详情读取基准测试：查询一个 Session 的全量派生数据（Turn + Part Index）
    let (target_sid_bytes, _) =
        crate::model::id::derive_session_id_parts("src-bench", "bench-session-025");
    let detail_start = std::time::Instant::now();
    let query_iterations = 100;
    for _ in 0..query_iterations {
        let mut stmt = conn
            .prepare(
                "SELECT t.turn_index, p.part_index
                 FROM conversation_turns t
                 JOIN conversation_part_index p
                   ON p.session_id = t.session_id AND p.turn_index = t.turn_index
                 WHERE t.session_id = ?1
                 ORDER BY t.turn_index, p.part_index",
            )
            .expect("prepare detail query");
        let rows = stmt
            .query_map([target_sid_bytes.as_slice()], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .expect("query map")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect rows");
        assert_eq!(rows.len(), turns_per_session * parts_per_turn);
    }
    let detail_elapsed = detail_start.elapsed();
    let avg_detail_micros = detail_elapsed.as_micros() / query_iterations as u128;

    println!(
        "Benchmark Metrics:\n  Total Sessions Written: {total_sessions}\n  Total Turns Written: {}\n  Total Parts Written: {}\n  Sync Write Duration: {:?}\n  Avg Detail Read Latency (over {query_iterations} runs): {} µs ({:.3} ms)",
        total_sessions * turns_per_session,
        total_sessions * turns_per_session * parts_per_turn,
        sync_elapsed,
        avg_detail_micros,
        avg_detail_micros as f64 / 1000.0
    );

    // #311：并行测试下墙钟耗时易受 CPU 抢占抖动影响，此处仅保留联表查询正确性与指标打印，不再硬断言绝对墙钟阈值

    cleanup_database(&db_path);
}

#[tokio::test]
async fn acceptance_spec_118_cleanup_util6_and_normalize_part_ids() {
    let db_path = temp_database_path("spec-118-cleanup-normalize");
    let pre_pool = crate::test_support::open_pre_492_pool(&db_path)
        .await
        .expect("open pre-492 db");
    pre_pool.close().await;

    let conn = Connection::open(&db_path).expect("open pre-492 database");

    // 1. 插入会话、轮次、零件（去租户化后不再携带 tenant_id 与 tenants 表）
    conn.execute(
        "INSERT INTO conversation_sessions (id, source_id, adapter_id, external_id, title, missing, created_at, imported_at)
         VALUES ('sess-default-1', 'src-1', 'adp-1', 'ext-1', 'Default Session', 0, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z')",
        [],
    ).expect("insert default session");

    conn.execute(
        "INSERT INTO conversation_turns (id, session_id, turn_index, prompt, started_at, imported_at)
         VALUES ('legacy-turn-default-1', 'sess-default-1', 0, 'prompt', '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z')",
        [],
    ).expect("insert default turn");

    conn.execute(
        "INSERT INTO conversation_parts (turn_id, part_index, id_key, kind, content)
         VALUES ('legacy-turn-default-1', 0, x'0000000000000001', 'answer', 'default answer')",
        [],
    )
    .expect("insert default part");
    // 清除一次性标记以模拟升级前存量库（#487）。
    conn.execute(
        "DELETE FROM app_settings WHERE settings_id = 'conversation.turn_identity_repair_v1'",
        [],
    )
    .expect("clear turn identity repair marker");
    drop(conn);

    // 4. 运行数据库打开流程（执行启动期位置身份自愈与规范化）
    let database = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("reopen migrated db");
    database.pool().close().await;

    // 5. 校验断言
    let conn = Connection::open(&db_path).expect("reopen migrated db");

    let default_sessions_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM conversation_sessions", [], |r| {
            r.get(0)
        })
        .expect("count default sessions");
    assert_eq!(default_sessions_count, 1, "default 会话必须完整保留");

    let total_turns_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM conversation_turns", [], |r| r.get(0))
        .expect("count remaining turns");
    assert_eq!(total_turns_count, 1, "收敛迁移后 default 轮次必须完整保留");

    let (head, tail) =
        crate::model::id::split_session_id_for_storage("sess-default-1", "src-1", "ext-1");
    let canonical_sid = crate::model::id::format_canonical_session_id(
        crate::model::ConversationRecordKind::Session,
        &head,
        &tail,
    );
    let expected_turn_id = crate::model::derive_turn_id("conversation-turn", &canonical_sid, 0);
    let expected_id_key = crate::model::id::derive_turn_id_key(&expected_turn_id).expect("id_key");
    let stored_id_key: Vec<u8> = conn
        .query_row("SELECT id_key FROM conversation_turns", [], |r| r.get(0))
        .expect("query converged id_key");
    assert_eq!(
        stored_id_key.as_slice(),
        expected_id_key.as_slice(),
        "轮次身份必须按收敛后的 canonical session_id 重算"
    );
    let legacy_parts_table: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'conversation_parts'",
            [],
            |r| r.get(0),
        )
        .expect("check legacy parts table dropped");
    assert_eq!(legacy_parts_table, 0, "旧 conversation_parts 表必须已退役");
    // E. 幂等性断言：再次运行 migrate_database 零副作用
    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("idempotent migration");

    cleanup_database(&db_path);
}

#[tokio::test]
async fn acceptance_spec_119_last_cwd_materialization_and_redundant_index_removal() {
    let db_path = temp_database_path("spec-119-last-cwd");
    let pre_pool = crate::test_support::open_pre_492_pool(&db_path)
        .await
        .expect("open pre-492 db");
    pre_pool.close().await;

    let conn = Connection::open(&db_path).expect("open database");

    // 1. 验证 idx_conversation_parts_tenant_turn 已被删除
    let index_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_conversation_parts_tenant_turn'",
            [],
            |r| r.get(0),
        )
        .expect("check index dropped");
    assert_eq!(
        index_count, 0,
        "idx_conversation_parts_tenant_turn 必须已被删除"
    );

    // 2. 验证 conversation_sessions 已包含 last_cwd 列
    let has_last_cwd: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('conversation_sessions') WHERE name = 'last_cwd'",
            [],
            |r| r.get(0),
        )
        .expect("check last_cwd column");
    assert_eq!(
        has_last_cwd, 1,
        "conversation_sessions 必须包含 last_cwd 列"
    );

    // 3. 插入一个会话、两个轮次、若干零件（带有不同工作目录 cwd）
    conn.execute_batch(
        r#"
        CREATE TABLE conversation_parts_old (
            tenant_id TEXT NOT NULL DEFAULT 'default',
            id TEXT NOT NULL,
            turn_id TEXT NOT NULL,
            part_index INTEGER NOT NULL,
            role TEXT NOT NULL,
            kind TEXT NOT NULL,
            text TEXT,
            cwd TEXT,
            PRIMARY KEY (tenant_id, id)
        );
        DROP TABLE conversation_parts;
        ALTER TABLE conversation_parts_old RENAME TO conversation_parts;
        "#,
    )
    .expect("recreate parts with cwd");

    conn.execute(
        "INSERT INTO conversation_sessions (id, source_id, adapter_id, external_id, title, missing, created_at, imported_at)
         VALUES ('sess-119', 'src-1', 'adp-1', 'ext-119', 'Spec 119 Session', 0, '2026-10-24T00:00:00Z', '2026-10-24T00:00:00Z')",
        [],
    ).expect("insert session");

    // 早期轮次：cwd 为 /path/old
    conn.execute(
        "INSERT INTO conversation_turns (id, session_id, turn_index, prompt, started_at, ended_at, imported_at)
         VALUES ('turn-119-1', 'sess-119', 0, 'first question', '2026-10-24T00:00:00Z', '2026-10-24T00:01:00Z', '2026-10-24T00:00:00Z')",
        [],
    ).expect("insert turn 1");

    conn.execute(
        "INSERT INTO conversation_parts (tenant_id, id, turn_id, part_index, role, kind, cwd, text)
         VALUES ('default', 'part-119-1-0', 'turn-119-1', 0, 'tool', 'tool', '/path/old', 'running')",
        [],
    ).expect("insert part 1-0");

    // 最新轮次：包含两个零件，最后一个有效 cwd 为 /path/latest
    conn.execute(
        "INSERT INTO conversation_turns (id, session_id, turn_index, prompt, started_at, ended_at, imported_at)
         VALUES ('turn-119-2', 'sess-119', 1, 'second question', '2026-10-24T00:02:00Z', '2026-10-24T00:03:00Z', '2026-10-24T00:02:00Z')",
        [],
    ).expect("insert turn 2");

    conn.execute(
        "INSERT INTO conversation_parts (tenant_id, id, turn_id, part_index, role, kind, cwd, text)
         VALUES ('default', 'part-119-2-0', 'turn-119-2', 0, 'assistant', 'text', NULL, 'thinking')",
        [],
    ).expect("insert part 2-0");

    conn.execute(
        "INSERT INTO conversation_parts (tenant_id, id, turn_id, part_index, role, kind, cwd, text)
         VALUES ('default', 'part-119-2-1', 'turn-119-2', 1, 'tool', 'command', '/path/latest', 'cargo test')",
        [],
    ).expect("insert part 2-1");

    // 4. 执行回填逻辑（与迁移 20261024000002 一致的 CTE UPDATE FROM）
    conn.execute_batch(
        r#"
        WITH latest_cwds AS (
            SELECT session_id, cwd
            FROM (
                SELECT t.session_id,
                       p.cwd,
                       ROW_NUMBER() OVER (
                           PARTITION BY t.session_id
                           ORDER BY COALESCE(t.ended_at, t.started_at) DESC,
                                    t.turn_index DESC,
                                    p.part_index DESC,
                                    p.id DESC
                       ) as rn
                FROM conversation_turns t
                JOIN conversation_parts p
                  ON p.turn_id = t.id
                WHERE p.cwd IS NOT NULL AND trim(p.cwd) <> ''
            )
            WHERE rn = 1
        )
        UPDATE conversation_sessions
        SET last_cwd = latest_cwds.cwd
        FROM latest_cwds
        WHERE conversation_sessions.id = latest_cwds.session_id;
        "#,
    )
    .expect("execute backfill statement");

    // 5. 校验断言
    let last_cwd: Option<String> = conn
        .query_row(
            "SELECT last_cwd FROM conversation_sessions WHERE id = 'sess-119'",
            [],
            |r| r.get(0),
        )
        .expect("query last_cwd");
    assert_eq!(
        last_cwd.as_deref(),
        Some("/path/latest"),
        "last_cwd 必须正确回填为最新非空工作目录"
    );

    // 6. 幂等性断言：恢复 pre-#492 的 `conversation_parts` 列布局后运行 migrate_database，
    //    确认 #492 收敛迁移保留 `last_cwd = /path/latest` 且二次运行零副作用。
    conn.execute_batch(
        r#"
        DROP TABLE conversation_parts;
        CREATE TABLE conversation_parts (
            turn_id TEXT NOT NULL,
            part_index INTEGER NOT NULL,
            id_key BLOB NOT NULL,
            kind TEXT NOT NULL,
            content TEXT,
            attrs_json TEXT,
            translated_text TEXT,
            PRIMARY KEY (turn_id, part_index)
        );
        "#,
    )
    .expect("restore pre-492 conversation_parts shape");
    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("idempotent migration 119");
    let conn = Connection::open(&db_path).expect("reopen migrated database");
    let last_cwd_after: Option<String> = conn
        .query_row(
            "SELECT last_cwd FROM conversation_sessions WHERE external_id = 'ext-119'",
            [],
            |r| r.get(0),
        )
        .expect("query last_cwd after #492");
    assert_eq!(last_cwd_after.as_deref(), Some("/path/latest"));
    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("second idempotent migration 119");

    cleanup_database(&db_path);
}

#[tokio::test]
async fn acceptance_spec_175_positional_turn_identity_migration_preserves_offline_sessions() {
    let db_path = temp_database_path("spec-175-positional-turn-identity");
    let pre_pool = crate::test_support::open_pre_492_pool(&db_path)
        .await
        .expect("open pre-492 db");
    pre_pool.close().await;

    let conn = Connection::open(&db_path).expect("open database");
    conn.execute_batch(
        r#"
        INSERT OR IGNORE INTO conversation_adapters (
            id, name, kind, version, enabled, trust_state, capabilities,
            input_kinds, created_at, updated_at
        ) VALUES ('legacy-adapter', 'Legacy', 'external', '1.0.0', 1, 'trusted',
                  '[]', '[]', '2026-11-06T00:00:00Z', '2026-11-06T00:00:00Z');
        INSERT OR IGNORE INTO conversation_streams (
            id, adapter_id, name, kind, location, created_at, updated_at
        ) VALUES ('legacy-source', 'legacy-adapter', 'Legacy source', 'directory',
                  '/tmp/legacy', '2026-11-06T00:00:00Z', '2026-11-06T00:00:00Z');
        INSERT INTO conversation_sessions (
            id, source_id, adapter_id, external_id, title, missing,
            created_at, imported_at
        ) VALUES
        ('legacy-session', 'legacy-source', 'legacy-adapter', 'ext-1', 'Legacy', 0,
         '2026-11-06T00:00:00Z', '2026-11-06T00:00:00Z'),
        ('legacy-offline-session', 'legacy-source', 'legacy-adapter', 'ext-2',
         'Offline', 1, '2026-11-06T00:00:00Z', '2026-11-06T00:00:00Z');

        INSERT INTO conversation_turns (
            id, session_id, turn_index, prompt, process, response,
            started_at, ended_at, model, imported_at
        ) VALUES
        ('legacy-turn-parent', 'legacy-session', 0, 'parent question',
         NULL, NULL, '2026-11-06T00:00:00Z', NULL, 'gpt', '2026-11-06T00:00:00Z'),
        ('legacy-turn-sub', 'legacy-session', 1, 'follow-up question',
         '{"parent_turn_id":"legacy-turn-parent"}',
         NULL, '2026-11-06T01:00:00Z', NULL, 'gpt', '2026-11-06T00:00:00Z'),
        ('legacy-turn-offline', 'legacy-offline-session', 0,
         'offline question', NULL, NULL, '2026-11-06T00:00:00Z', NULL, 'gpt',
         '2026-11-06T00:00:00Z'),
        ('legacy-turn-orphan', 'legacy-missing-session', 0,
         'orphan question', NULL, NULL, '2026-11-06T00:00:00Z', NULL, 'gpt',
         '2026-11-06T00:00:00Z');

        INSERT INTO web_record_sessions (
            id, source_id, adapter_id, external_id, title, missing,
            created_at, imported_at
        ) VALUES ('legacy-web-session', 'legacy-source', 'legacy-adapter',
                  'ext-web', 'Legacy web', 0, '2026-11-06T00:00:00Z', '2026-11-06T00:00:00Z');
        INSERT INTO web_record_turns (
            id, session_id, turn_index, prompt, process, response,
            started_at, ended_at, model, imported_at
        ) VALUES ('legacy-web-turn', 'legacy-web-session', 0,
                  'web question', NULL, NULL, '2026-11-06T00:00:00Z', NULL, 'gpt',
                  '2026-11-06T00:00:00Z');

        INSERT INTO conversation_parts (
            turn_id, part_index, id_key, kind, content, attrs_json, translated_text
        ) VALUES
        ('legacy-turn-parent', 0, x'0000000000000001', 'answer',
         'parent answer body', NULL, NULL),
        ('legacy-turn-offline', 0, x'0000000000000002', 'answer',
         'offline answer body', NULL, NULL);
        -- 清除一次性标记以模拟升级前存量库（#487）。
        DELETE FROM app_settings WHERE settings_id = 'conversation.turn_identity_repair_v1';
        "#,
    )
    .expect("seed legacy 14-column turns");
    drop(conn);

    let database = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
        .await
        .expect("apply positional turn identity migration");
    database.pool().close().await;

    let conn = Connection::open(&db_path).expect("open migrated database");

    // A. 收敛迁移后表结构达到 #492 三层存储 20/19 列热表终态
    for (table, expected_len) in [
        ("conversation_turns", 20usize),
        ("web_record_turns", 19usize),
    ] {
        let columns: Vec<String> = conn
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
            expected_len,
            "{table} 必须收敛为 #492 三层热表结构"
        );
    }

    // B. 离线会话与父引用全部无损迁移到 BLOB(16) 主键体系
    let (live_sid, live_tail) =
        crate::model::id::split_session_id_for_storage("legacy-session", "legacy-source", "ext-1");
    let (off_sid, off_tail) = crate::model::id::split_session_id_for_storage(
        "legacy-offline-session",
        "legacy-source",
        "ext-2",
    );
    let live_canonical = crate::model::id::format_canonical_session_id(
        crate::model::ConversationRecordKind::Session,
        &live_sid,
        &live_tail,
    );
    let off_canonical = crate::model::id::format_canonical_session_id(
        crate::model::ConversationRecordKind::Session,
        &off_sid,
        &off_tail,
    );
    let parent_turn_id = crate::model::derive_turn_id("conversation-turn", &live_canonical, 0);
    let child_turn_id = crate::model::derive_turn_id("conversation-turn", &live_canonical, 1);
    let offline_turn_id = crate::model::derive_turn_id("conversation-turn", &off_canonical, 0);
    let parent_key = crate::model::id::derive_turn_id_key(&parent_turn_id).unwrap();
    let child_key = crate::model::id::derive_turn_id_key(&child_turn_id).unwrap();
    let offline_key = crate::model::id::derive_turn_id_key(&offline_turn_id).unwrap();

    let rows: Vec<(Vec<u8>, i64, String, Option<i64>)> = conn
        .prepare(
            "SELECT id_key, turn_index, started_at, parent_turn_idx \
             FROM conversation_turns ORDER BY session_id, turn_index",
        )
        .expect("prepare turn rows")
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .expect("query turn rows")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect turn rows");
    let mut actual_keys: Vec<Vec<u8>> = rows.iter().map(|r| r.0.clone()).collect();
    actual_keys.sort();
    let mut expected_keys = vec![
        parent_key.to_vec(),
        child_key.to_vec(),
        offline_key.to_vec(),
    ];
    expected_keys.sort();
    assert_eq!(
        actual_keys, expected_keys,
        "有效会话与离线会话轮次必须全部无损收敛"
    );
    assert!(rows.iter().all(|r| !r.2.trim().is_empty()));
    let child_row = rows.iter().find(|r| r.0 == child_key).expect("child turn");
    assert_eq!(
        child_row.3,
        Some(0),
        "父轮次引用必须换算为 parent_turn_idx = 0"
    );

    // C. 离线会话文档事实零丢失
    let offline_docs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM conversation_turn_docs WHERE session_id = ?1 AND turn_index = 0",
            [off_sid.as_slice()],
            |row| row.get(0),
        )
        .expect("count offline docs");
    assert_eq!(offline_docs, 1, "源文件已移除的离线会话必须完整保留");

    let (web_sid, web_tail) = crate::model::id::split_session_id_for_storage(
        "legacy-web-session",
        "legacy-source",
        "ext-web",
    );
    let web_canonical = crate::model::id::format_canonical_session_id(
        crate::model::ConversationRecordKind::Web,
        &web_sid,
        &web_tail,
    );
    let web_turn_id = crate::model::derive_turn_id("web-record-turn", &web_canonical, 0);
    let web_key = crate::model::id::derive_turn_id_key(&web_turn_id).unwrap();
    let web_row: (Vec<u8>, i64) = conn
        .query_row(
            "SELECT id_key, turn_index FROM web_record_turns",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("query web turn");
    assert_eq!(web_row, (web_key.to_vec(), 0), "web 记录族必须对称收敛");

    // E. 幂等：再次迁移零写入
    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("idempotent migration");
    let conn = Connection::open(&db_path).expect("reopen database");
    let keys_after: Vec<Vec<u8>> = conn
        .prepare("SELECT id_key FROM conversation_turns ORDER BY id_key")
        .expect("prepare idempotent ids")
        .query_map([], |row| row.get::<_, Vec<u8>>(0))
        .expect("query idempotent ids")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect idempotent ids");
    assert_eq!(keys_after, expected_keys, "二次迁移必须完全幂等");

    cleanup_database(&db_path);
}

/// `20261106000001` 首版（内连接版）已经应用过的库只需对齐账本校验和，不必重跑迁移。

#[tokio::test]
async fn startup_converges_legacy_absolute_paths_across_all_columns() {
    let db_path = temp_database_path("path-anchor-converge");

    let home = dirs::home_dir()
        .expect("home directory")
        .to_string_lossy()
        .into_owned();
    let project_abs = format!("{home}/code-space/legacy");
    let locator_abs = format!("{home}/.claude/projects/legacy/session.jsonl");

    let (legacy_sid, legacy_tail) =
        crate::model::id::derive_session_id_parts("src-legacy", "ext-legacy");
    let (tmp_sid, tmp_tail) = crate::model::id::derive_session_id_parts("src-tmp", "ext-tmp");
    {
        let database = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
            .await
            .expect("open database");
        let pool = database.pool();

        sqlx::query(
            "INSERT INTO conversation_sessions (\
                session_id, id_hash_tail, source_id, adapter_id, external_id, title, project_path, \
                source_locator, last_cwd, missing, created_at, imported_at, execution_origin, \
                user_visible\
             ) VALUES (?1, ?2, 'src-legacy', 'adapter-legacy', 'ext-legacy', \
                'Legacy', ?3, ?4, ?3, 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', \
                'user', 1)",
        )
        .bind(legacy_sid.as_slice())
        .bind(legacy_tail.as_slice())
        .bind(&project_abs)
        .bind(&locator_abs)
        .execute(pool)
        .await
        .expect("insert legacy session");

        // 不可折叠的路径（/tmp）必须原样保留——这是 ADR-0020 允许的降级，不是遗漏。
        sqlx::query(
            "INSERT INTO conversation_sessions (\
                session_id, id_hash_tail, source_id, adapter_id, external_id, title, project_path, \
                missing, created_at, imported_at, execution_origin, user_visible\
             ) VALUES (?1, ?2, 'src-tmp', 'adapter-tmp', 'ext-tmp', 'Tmp', \
                '/tmp/keep-as-is', 0, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'user', 1)",
        )
        .bind(tmp_sid.as_slice())
        .bind(tmp_tail.as_slice())
        .execute(pool)
        .await
        .expect("insert tmp session");

        // 清除一次性标记以模拟升级前存量库（#487）。
        sqlx::query(
            "DELETE FROM app_settings WHERE settings_id = 'conversation.path_convergence_v1'",
        )
        .execute(pool)
        .await
        .expect("clear path convergence marker");

        pool.close().await;
    }

    {
        let database = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
            .await
            .expect("reopen database");
        let pool = database.pool();

        let row: (Option<String>, Option<String>, Option<String>) = sqlx::query_as(
            "SELECT project_path, source_locator, last_cwd FROM conversation_sessions \
             WHERE session_id = ?1",
        )
        .bind(legacy_sid.as_slice())
        .fetch_one(pool)
        .await
        .expect("legacy session row");
        assert_eq!(
            row.0.as_deref(),
            Some("~/code-space/legacy"),
            "project_path 必须在启动期收敛为锚点"
        );
        assert_eq!(
            row.1.as_deref(),
            Some("~/.claude/projects/legacy/session.jsonl"),
            "source_locator 必须在启动期收敛为锚点"
        );
        assert_eq!(
            row.2.as_deref(),
            Some("~/code-space/legacy"),
            "last_cwd 必须在启动期收敛为锚点"
        );

        let kept: Option<String> = sqlx::query_scalar(
            "SELECT project_path FROM conversation_sessions \
             WHERE session_id = ?1",
        )
        .bind(tmp_sid.as_slice())
        .fetch_one(pool)
        .await
        .expect("tmp session row");
        assert_eq!(
            kept.as_deref(),
            Some("/tmp/keep-as-is"),
            "不可折叠的路径必须原样保留，不能被改写成假锚点"
        );

        pool.close().await;
    }

    {
        let database = open_migrated_database(&db_path, DatabasePoolProfile::ResidentHost)
            .await
            .expect("reopen database again");
        let project_path: Option<String> = sqlx::query_scalar(
            "SELECT project_path FROM conversation_sessions \
             WHERE session_id = ?1",
        )
        .bind(legacy_sid.as_slice())
        .fetch_one(database.pool())
        .await
        .expect("project_path after second startup");
        assert_eq!(
            project_path.as_deref(),
            Some("~/code-space/legacy"),
            "二次启动不应改动已折叠的值（收敛必须幂等）"
        );
        database.pool().close().await;
    }

    cleanup_database(&db_path);
}

#[tokio::test]
async fn conversation_adapter_flexible_boolean_deserialization_from_sqlite_integers() {
    let db_path = temp_database_path("flexible-bool-deser");
    let pool = open_migrated_pool_native(&db_path)
        .await
        .expect("open migrated pool");

    // 1. Insert an extension row with integer runtime_ready = 1 in capability_meta_json
    let meta_json_with_int_bool = serde_json::json!({
        "record_kind": "session",
        "manifest_path": "/fake/manifest.json",
        "adapter_manifest_path": "/fake/adapter.json",
        "runtime_protocol": "acp",
        "runtime_ready": 1,
        "origin": "managed_release",
        "update_policy": "manual",
        "runtime_gate_status": "ready"
    })
    .to_string();

    sqlx::query(
        r#"
        INSERT INTO app_extensions (
            extension_id, capability_kind, target_id, display_name, active_version,
            distribution_type, install_dir, enabled, installation_status, runtime_status,
            error_code, error_message, checked_at, installed_at, updated_at, capability_meta_json
        ) VALUES (
            'test-pkg-int-bool', 'conversation.adapter', 'test-adapter-int-bool', 'Test Adapter', '1.0.0',
            'archive', '/tmp/install', 1, 'ready', 'ready',
            NULL, NULL, '2026-10-31T00:00:00Z', '2026-10-31T00:00:00Z', '2026-10-31T00:00:00Z', ?1
        )
        "#,
    )
    .bind(&meta_json_with_int_bool)
    .execute(&pool)
    .await
    .expect("insert extension with integer bool");

    let pkg = crate::adapters::packages::load_conversation_adapter_package_sqlx(
        &pool,
        "test-pkg-int-bool",
    )
    .await
    .expect("load package")
    .expect("package exists");
    assert!(
        pkg.runtime_ready,
        "runtime_ready must deserialize 1 to true"
    );

    // 2. Insert a catalog release with integer breaking_change = 1 and nested JSON objects
    // matching migration 20261031000001's json(...) output in release_meta_json.
    let release_meta_with_int_bool = serde_json::json!({
        "core_compatibility": ">=1.0.0",
        "changelog_markdown": "test changes",
        "breaking_change": 1,
        "runtime_protocol": "acp",
        "record_kind": "session",
        "package_manifest_file": "manifest.json",
        "adapter_manifest_file": "adapter.json",
        "adapter_manifest_json": { "id": "test-adapter-int-bool", "version": "1.0.0" },
        "source_json": { "type": "github", "url": "https://test.catalog/repo" }
    })
    .to_string();

    sqlx::query(
        r#"
        INSERT INTO app_extension_catalog_releases (
            catalog_source, extension_id, version, capability_kind, target_id,
            display_name, publisher, channel, released_at, artifact_url,
            artifact_size, artifact_sha256, release_meta_json, fetched_at
        ) VALUES (
            'https://test.catalog/repo', 'test-pkg-int-bool', '1.0.0', 'conversation.adapter', 'test-adapter-int-bool',
            'Test Adapter', 'Publisher', 'stable', '2026-10-31T00:00:00Z', 'https://test.catalog/art.zip',
            1024, 'abc123sha', ?1, '2026-10-31T00:00:00Z'
        )
        "#,
    )
    .bind(&release_meta_with_int_bool)
    .execute(&pool)
    .await
    .expect("insert release with integer bool");

    let releases =
        crate::adapters::package_releases::list_conversation_adapter_catalog_releases_sqlx(
            &pool,
            "https://test.catalog/repo",
            Some("test-pkg-int-bool"),
        )
        .await
        .expect("list releases");
    assert_eq!(releases.len(), 1);
    assert!(
        releases[0].breaking_change,
        "breaking_change must deserialize 1 to true"
    );
    let parsed_manifest: serde_json::Value = serde_json::from_str(
        releases[0]
            .adapter_manifest_json
            .as_deref()
            .expect("adapter_manifest_json preserved"),
    )
    .expect("adapter_manifest_json valid JSON");
    assert_eq!(parsed_manifest["id"], "test-adapter-int-bool");
    let parsed_source: serde_json::Value = serde_json::from_str(
        releases[0]
            .source_json
            .as_deref()
            .expect("source_json preserved"),
    )
    .expect("source_json valid JSON");
    assert_eq!(parsed_source["type"], "github");

    cleanup_database(&db_path);
}
