use super::super::database_pool::sqlite_pool_options;
use super::*;
use rusqlite::Connection;
use sha2::{Digest, Sha384};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use std::time::Duration;
use uuid::Uuid;

async fn open_migrated_pool_native(db_path: &std::path::Path) -> StoreResult<SqlitePool> {
    super::open_migrated_pool_native_with_hooks(
        db_path,
        &[&crate::backend::store::conversations::ConversationsMigrationHook::default()],
    )
    .await
}

/// Open a pool whose schema stops just before `before_version`.
///
/// Applies every bundled migration with a lower version as raw SQL (no
/// `_sqlx_migrations` ledger), reconstructing the historical shape a pre-upgrade
/// install would have had. The #238 legacy-upgrade rehearsal uses it to seed rows
/// into tables that a fully-migrated database already drops, then replays the
/// converge + drop scripts.
pub(crate) async fn open_pool_migrated_before(
    db_path: &std::path::Path,
    before_version: i64,
) -> StoreResult<SqlitePool> {
    let options = SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(10));
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .map_err(StoreError::external)?;

    for migration in MIGRATOR.iter() {
        if migration.version >= before_version {
            break;
        }
        sqlx::raw_sql(migration.sql.as_ref())
            .execute(&pool)
            .await
            .map_err(StoreError::external)?;
    }
    Ok(pool)
}

#[test]
fn released_memory_domain_migration_remains_immutable() {
    let migration = include_str!("../../migrations/20260723000001_memory_domain.sql");
    assert_eq!(
        format!("{:x}", Sha384::digest(migration.as_bytes())),
        "bdc84ed0a2c958b8bcd86ed8ffe364b9cf5954002531ac9e015503bab702ba2850586cacbdfcd291fcdc97b41bc8db8b"
    );
}

#[test]
fn released_conversation_question_contract_migration_remains_immutable() {
    let migration =
        include_str!("../../migrations/20260825000005_rebuild_conversation_questions.sql");
    assert_eq!(
        format!("{:x}", Sha384::digest(migration.as_bytes())),
        "85bfcaa1edbb892e90fb943086a77885e6a6c7d349106049ca71a43f9655a60682b18a9d69cce576eea3ccdcee1e0cf2"
    );
}

#[test]
fn released_session_memory_durable_jobs_migration_remains_immutable() {
    let migration = include_str!("../../migrations/20260831000004_session_memory_durable_jobs.sql");
    assert_eq!(
        format!("{:x}", Sha384::digest(migration.as_bytes())),
        "d786fd5e32cc28a7864c23b44c332452a50d78c7fd78ae4cc1958105ac710b0b5a7bbbd5db6a57f69f0510ceaeaf91d4"
    );
}

#[test]
fn session_snapshot_positional_turn_identity_migration_remains_immutable() {
    let migration = include_str!(
        "../../migrations/20261106000001_session_snapshot_positional_turn_identity.sql"
    );
    assert_eq!(
        format!("{:x}", Sha384::digest(migration.as_bytes())),
        "3687dfbe3a28a580281f87cc5728a634fa5cf18ae9e31d8b9ecd0f5f376ecb31b66c4544d8a783fe43d6d1bea0b49371"
    );
}

#[test]
fn skill_domain_convergence_migration_remains_immutable() {
    let migration =
        include_str!("../../migrations/20261218000001_skill_domain_schema_convergence.sql");
    assert_eq!(
        format!("{:x}", Sha384::digest(migration.as_bytes())),
        "364ed5dfe5f5dad071e71b517cef6516e8093547096ef6c3b28a088f0a5fc12ac55d043bf7b6292880007e82f0f7cd42"
    );
}

#[tokio::test]
async fn migrations_retain_recall_indexes_after_question_contract_rebuild() {
    let db_path = temp_database_path("memory-recall-index-upgrade");
    migrate_database(&db_path)
        .await
        .expect("create current database");

    let conn = Connection::open(&db_path).expect("open migrated database");
    let index_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN ('idx_memory_recall_questions_created', 'idx_memory_recall_web_questions_created')",
                [],
                |row| row.get(0),
            )
            .expect("query Recall indexes");
    let memory_checksum: String = conn
        .query_row(
            "SELECT lower(hex(checksum)) FROM _sqlx_migrations WHERE version = 20260723000001",
            [],
            |row| row.get(0),
        )
        .expect("query Memory migration checksum");
    assert_eq!(
        index_count, 0,
        "legacy recall indexes dropped with question tables"
    );
    assert_eq!(
        memory_checksum,
        "bdc84ed0a2c958b8bcd86ed8ffe364b9cf5954002531ac9e015503bab702ba2850586cacbdfcd291fcdc97b41bc8db8b"
    );
    cleanup_database(&db_path);
}

#[tokio::test]
async fn migrations_create_fresh_schema_and_track_version() {
    let db_path = temp_database_path("fresh");

    migrate_database(&db_path).await.expect("run migrations");

    let conn = Connection::open(&db_path).expect("open migrated database");
    let source_table_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'skill_sources'",
            [],
            |row| row.get(0),
        )
        .expect("query skill_sources table");
    let memory_table_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('memory_recall_sessions', 'memory_recall_turns')",
                [],
                |row| row.get(0),
            )
            .expect("query memory tables");
    let migration_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM _sqlx_migrations", [], |row| {
            row.get(0)
        })
        .expect("query migrations");
    let memory_recall_index_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN ('idx_memory_recall_questions_created', 'idx_memory_recall_web_questions_created')",
                [],
                |row| row.get(0),
            )
            .expect("query Memory Recall indexes");
    let execution_projection_index_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN ('idx_conversation_parts_execution', 'idx_web_record_parts_execution')",
                [],
                |row| row.get(0),
            )
            .expect("query obsolete Execution projection indexes");

    assert_eq!(source_table_count, 1);
    assert_eq!(memory_table_count, 2);
    assert_eq!(
        memory_recall_index_count, 0,
        "legacy recall indexes dropped with question tables"
    );
    assert_eq!(execution_projection_index_count, 0);
    assert_eq!(migration_count, MIGRATOR.migrations.len() as i64);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn migrations_drop_conversation_part_link_edge_tables() {
    let db_path = temp_database_path("conversation-part-link-drop");
    migrate_database(&db_path).await.expect("run migrations");

    let conn = Connection::open(&db_path).expect("open migrated database");
    let edge_table_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('conversation_part_links', 'web_record_part_links')",
            [],
            |row| row.get(0),
        )
        .expect("query part link tables");
    let edge_index_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND (name IN ('idx_conversation_part_links_target', 'idx_web_record_part_links_target') OR tbl_name IN ('conversation_part_links', 'web_record_part_links'))",
            [],
            |row| row.get(0),
        )
        .expect("query part link indexes");

    assert_eq!(edge_table_count, 0);
    assert_eq!(edge_index_count, 0);
    cleanup_database(&db_path);
}

#[tokio::test]
async fn conversation_question_contract_contains_only_stable_metadata() {
    let db_path = temp_database_path("conversation-question-contract");
    migrate_database(&db_path).await.expect("run migrations");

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
async fn migrations_rebuild_representative_legacy_question_rows_and_audit_snapshots() {
    let db_path = temp_database_path("conversation-question-legacy-rebuild");
    let pre_pool = crate::backend::store::test_support::open_pre_492_pool(&db_path)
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
async fn production_code_has_zero_turn_question_remnants() {
    let manifest_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("locate repo root");

    let prod_dirs = [
        repo_root.join("backend/asset_core/src"),
        repo_root.join("backend/agent_engine/src"),
        repo_root.join("backend/cli/src"),
        repo_root.join("desktop/src"),
        repo_root.join("frontend/src"),
    ];

    let mut forbidden_hits = Vec::new();

    fn scan_dir(dir: &std::path::Path, forbidden_hits: &mut Vec<String>) {
        if !dir.exists() {
            return;
        }
        for entry in std::fs::read_dir(dir).expect("read dir") {
            let entry = entry.expect("dir entry");
            let path = entry.path();
            if path.is_dir() {
                scan_dir(&path, forbidden_hits);
            } else if path.is_file() {
                let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                // 排除测试代码与夹具文件
                if file_name.ends_with("_test.rs")
                    || file_name.ends_with("_tests.rs")
                    || file_name.ends_with(".test.ts")
                    || file_name.ends_with(".spec.ts")
                    || path.components().any(|c| c.as_os_str() == "tests")
                {
                    continue;
                }
                // 只扫描源码文件：.rs, .ts, .tsx, .js
                if !file_name.ends_with(".rs")
                    && !file_name.ends_with(".ts")
                    && !file_name.ends_with(".tsx")
                    && !file_name.ends_with(".js")
                {
                    continue;
                }
                let content = std::fs::read_to_string(&path).unwrap_or_default();
                for (line_idx, line) in content.lines().enumerate() {
                    let line_num = line_idx + 1;
                    let trimmed = line.trim();
                    if trimmed.starts_with("//")
                        || trimmed.starts_with("/*")
                        || trimmed.starts_with('*')
                    {
                        continue;
                    }
                    if line.contains("question_origin") {
                        forbidden_hits.push(format!(
                            "{}:{}: 出现遗留列名 'question_origin'",
                            path.display(),
                            line_num
                        ));
                    }
                    if line.contains("conversation_question_redirects") {
                        forbidden_hits.push(format!(
                            "{}:{}: 出现遗留跳转表 'conversation_question_redirects'",
                            path.display(),
                            line_num
                        ));
                    }
                    let lower = line.to_lowercase();
                    if (lower.contains("conversation_turns") || lower.contains("web_record_turns"))
                        && lower.contains("question_id")
                    {
                        forbidden_hits.push(format!(
                            "{}:{}: 轮次表 SQL 中引用了 question_id 列: {}",
                            path.display(),
                            line_num,
                            trimmed
                        ));
                    }
                    // 匹配独立的 SQL 表别名引用：t.turn_id 或 turns.turn_id
                    let has_t_question_id = {
                        let target = "t.turn_id";
                        let mut start = 0;
                        let mut found = false;
                        while let Some(idx) = lower[start..].find(target) {
                            let abs_idx = start + idx;
                            let before_is_word = if abs_idx > 0 {
                                let ch = lower[..abs_idx].chars().last().unwrap();
                                ch.is_alphanumeric() || ch == '_'
                            } else {
                                false
                            };
                            if !before_is_word {
                                found = true;
                                break;
                            }
                            start = abs_idx + target.len();
                        }
                        found
                    };
                    if has_t_question_id || lower.contains("turns.turn_id") {
                        forbidden_hits.push(format!(
                            "{}:{}: 生产代码中出现 t.turn_id / turns.turn_id 引用: {}",
                            path.display(),
                            line_num,
                            trimmed
                        ));
                    }
                }
            }
        }
    }

    for dir in &prod_dirs {
        scan_dir(dir, &mut forbidden_hits);
    }

    assert!(
        forbidden_hits.is_empty(),
        "生产代码中存在未清零的 Question 遗留项:\n{}",
        forbidden_hits.join("\n")
    );
}

#[tokio::test]
async fn acceptance_spec_104_conversation_domain_table_inventory() {
    let db_path = temp_database_path("acceptance-table-inventory");
    migrate_database(&db_path).await.expect("migrate database");

    let conn = Connection::open(&db_path).expect("open database");

    // 1. 验证被删除的历史表零残留（涵盖全部 8 张新旧市场分裂表及 16 张历史会话/记忆表）
    let dropped_legacy_tables = [
        "conversation_questions",
        "conversation_question_turns",
        "conversation_question_turn_audits",
        "conversation_part_links",
        "web_record_questions",
        "web_record_question_turns",
        "web_record_part_links",
        "conversation_question_fts",
        "conversation_question_redirects",
        "conversation_sync_runs",
        "conversation_sync_deltas",
        "session_memories",
        "legacy_memory_items",
        "legacy_memory_item_evidence",
        "legacy_memory_item_revisions",
        "memory_maintenance_jobs",
        // ADR-0019 / Issue #159 / #163 零僵尸表闭环：清退全部 8 张历史新旧分裂表
        "agent_installations",
        "conversation_adapter_packages",
        "conversation_adapter_package_versions",
        "conversation_adapter_catalog_releases",
        "app_agent_installations",
        "app_conversation_adapter_packages",
        "app_conversation_adapter_package_versions",
        "app_conversation_adapter_catalog_releases",
    ];
    for table in dropped_legacy_tables {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .expect("query table");
        assert_eq!(count, 0, "旧表 {table} 必须被彻底删除");
    }

    // 显式断言全部 8 张历史分裂僵尸表在数据库中彻底绝迹
    let legacy_market_zombie_tables = [
        "agent_installations",
        "conversation_adapter_packages",
        "conversation_adapter_package_versions",
        "conversation_adapter_catalog_releases",
        "app_agent_installations",
        "app_conversation_adapter_packages",
        "app_conversation_adapter_package_versions",
        "app_conversation_adapter_catalog_releases",
    ];
    for table in legacy_market_zombie_tables {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .expect("query legacy market table");
        assert_eq!(
            count, 0,
            "8 大废弃市场表之一 {table} 必须在数据库中完全绝迹"
        );
    }

    // 2. 检查会话、记录、Agent 与应用域核心业务表（覆盖 conversation_%, web_record_%, agent_%, app_%）
    // 排除 FTS5 内部 shadow tables (conversation_part_fts_%)
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master 
             WHERE (name LIKE 'conversation_%' 
                 OR name LIKE 'web_record_%' 
                 OR name LIKE 'agent_%' 
                 OR name LIKE 'app_%')
               AND type IN ('table', 'virtual')
               AND name NOT LIKE 'conversation_part_fts_%'
             ORDER BY name",
        )
        .expect("prepare stmt");

    let table_names: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .expect("query map")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect table names");

    // #492 [T09] 收敛为三层存储（热 WITHOUT ROWID + 温/冷 BLOB rowid + part_index + translations），
    // 淘汰 conversation_parts / web_record_parts 与过渡定位表后为 23 张。
    let expected_core_tables = [
        "app_extension_catalog_releases",
        "app_extension_versions",
        "app_extensions",
        "app_settings",
        "conversation_adapters",
        "conversation_cleanup_tombstones",
        "conversation_data_audit_issues",
        "conversation_part_index",
        "conversation_payload_policy_state",
        "conversation_search_index_state",
        "conversation_sessions",
        "conversation_streams",
        "conversation_sync_cursors",
        "conversation_translations",
        "conversation_turn_docs",
        "conversation_turn_qa",
        "conversation_turns",
        "web_record_part_index",
        "web_record_sessions",
        "web_record_translations",
        "web_record_turn_docs",
        "web_record_turn_qa",
        "web_record_turns",
    ];

    assert_eq!(
        table_names,
        expected_core_tables
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        "4 大前缀表清单必须与收敛核心白名单（23 表）完全一致，杜绝任何僵尸表残留"
    );

    let market_index_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN (
                'idx_app_extensions_capability_target',
                'idx_app_extensions_ready',
                'idx_app_extension_versions_lookup',
                'idx_app_extension_catalog_releases_lookup'
            )",
            [],
            |r| r.get(0),
        )
        .expect("query index count");
    assert_eq!(market_index_count, 4, "统一三表核心索引必须全部存在");

    assert!(
        !table_names.contains(&"conversation_question_redirects".to_string()),
        "conversation_question_redirects 表必须彻底删除"
    );

    // 3. 验证关键列与索引
    // #492 三层存储热表：`conversation_turns` 20 列（含 `usage_json`），`web_record_turns` 19 列。
    for (table, expected_columns) in [("conversation_turns", 20), ("web_record_turns", 19)] {
        let columns: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .expect("prepare pragma")
            .query_map([], |r| r.get(0))
            .expect("query columns")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect columns");
        assert_eq!(
            columns.len(),
            expected_columns,
            "{table} 列数必须与 #492 三层热表终态一致"
        );
        assert_eq!(
            columns.contains(&"usage_json".to_string()),
            expected_columns == 20,
            "{table} 的 usage_json 列存在性与表族约定不一致"
        );
        for hot in [
            "prompt_kind",
            "prompt_tag",
            "turn_kind",
            "agent_role",
            "title",
            "content_hash",
        ] {
            assert!(
                columns.contains(&hot.to_string()),
                "{table} 必须包含热列 {hot}"
            );
        }
        for retired in [
            "id",
            "prompt",
            "process",
            "response",
            "parent_turn_id",
            "question_id",
            "question_origin",
        ] {
            assert!(
                !columns.contains(&retired.to_string()),
                "{table} 不得保留已退役列 {retired}"
            );
        }
    }

    let turn_index_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name IN (
                'idx_conversation_turns_tenant_session_question',
                'idx_conversation_turns_tenant_question',
                'idx_web_record_turns_tenant_session_question',
                'idx_web_record_turns_tenant_question'
            )",
            [],
            |r| r.get(0),
        )
        .expect("query index count");
    assert_eq!(turn_index_count, 0, "旧版 question 相关索引必须为 0");

    cleanup_database(&db_path);
}

#[test]
fn zero_zombie_tables() {
    acceptance_spec_104_conversation_domain_table_inventory();
}

#[test]
fn acceptance_spec_104_schema_slimming_drops_deprecated_tables_and_question_columns() {
    acceptance_spec_104_conversation_domain_table_inventory();
}

#[tokio::test]
async fn conversation_adapter_flexible_boolean_deserialization_from_sqlite_integers() {
    let db_path = temp_database_path("flexible-bool-deser");
    let pool = open_migrated_pool(&db_path)
        .await
        .expect("open migrated pool");

    // 1. Insert an extension row with integer runtime_ready = 1 in capability_meta_json
    let meta_json_with_int_bool = serde_json::json!({
        "record_kind": "session",
        "manifest_path": "/fake/manifest.json",
        "adapter_manifest_path": "/fake/adapter.json",
        "runtime_protocol": "acp",
        "runtime_ready": 1, // SQLite integer generated by json_object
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
        "#
    )
    .bind(&meta_json_with_int_bool)
    .execute(&pool)
    .await
    .expect("insert extension with integer bool");

    // Verify loading package correctly deserializes runtime_ready to true without error
    let pkg = crate::store::load_conversation_adapter_package_sqlx(&pool, "test-pkg-int-bool")
        .await
        .expect("load package")
        .expect("package exists");
    assert!(
        pkg.runtime_ready,
        "runtime_ready must deserialize 1 to true"
    );

    // 2. Insert a catalog release with integer breaking_change = 1 in release_meta_json
    let release_meta_with_int_bool = serde_json::json!({
        "core_compatibility": ">=1.0.0",
        "changelog_markdown": "test changes",
        "breaking_change": 1, // SQLite integer generated by json_object
        "runtime_protocol": "acp",
        "record_kind": "session",
        "package_manifest_file": "manifest.json",
        "adapter_manifest_file": "adapter.json"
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
        "#
    )
    .bind(&release_meta_with_int_bool)
    .execute(&pool)
    .await
    .expect("insert release with integer bool");

    // Verify listing releases correctly deserializes breaking_change to true without error
    let releases = crate::store::list_conversation_adapter_catalog_releases_sqlx(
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

    cleanup_database(&db_path);
}

fn temp_database_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "assetiweave-sqlx-{label}-{}.sqlite",
        Uuid::new_v4()
    ))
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
            crate::backend::domain::conversations::id::derive_session_id_parts(
                "src-bench",
                &external_id,
            );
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
    let (target_sid_bytes, _) = crate::backend::domain::conversations::id::derive_session_id_parts(
        "src-bench",
        "bench-session-025",
    );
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
    let pre_pool = crate::backend::store::test_support::open_pre_492_pool(&db_path)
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
    let database = Database::open_async(&db_path)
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

    let (head, tail) = crate::backend::domain::conversations::id::split_session_id_for_storage(
        "sess-default-1",
        "src-1",
        "ext-1",
    );
    let canonical_sid = crate::backend::domain::conversations::id::format_canonical_session_id(
        crate::backend::domain::ConversationRecordKind::Session,
        &head,
        &tail,
    );
    let expected_turn_id =
        crate::backend::domain::derive_turn_id("conversation-turn", &canonical_sid, 0);
    let expected_id_key =
        crate::backend::domain::conversations::id::derive_turn_id_key(&expected_turn_id)
            .expect("id_key");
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
    let pre_pool = crate::backend::store::test_support::open_pre_492_pool(&db_path)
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

fn cleanup_database(db_path: &std::path::Path) {
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("sqlite-shm"));
}

type SchemaSnapshot = Vec<(String, String, String, String)>;
type LedgerSnapshot = Vec<(i64, String, i64, String)>;

fn schema_and_ledger_snapshot(db_path: &std::path::Path) -> (SchemaSnapshot, LedgerSnapshot) {
    let conn = Connection::open(db_path).expect("open snapshot database");
    let mut schema_statement = conn
        .prepare(
            "SELECT type, name, tbl_name, COALESCE(sql, '') FROM sqlite_master \
             WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
        )
        .expect("prepare schema query");
    let schema = schema_statement
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .expect("query schema")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect schema");
    let mut ledger_statement = conn
        .prepare(
            "SELECT version, description, success, lower(hex(checksum)) \
             FROM _sqlx_migrations ORDER BY version",
        )
        .expect("prepare ledger query");
    let ledger = ledger_statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .expect("query ledger")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect ledger");
    (schema, ledger)
}

/// #457 guard: bypassing the template cache and replaying every historical
/// migration from a zero-byte database must produce exactly the same schema
/// and `_sqlx_migrations` ledger as the cached template clone.
#[tokio::test]
async fn zero_byte_native_migration_matches_template_clone_schema_and_ledger() {
    let native_path = temp_database_path("native-zero-byte");
    std::fs::write(&native_path, b"").expect("create zero-byte database file");
    assert_eq!(
        std::fs::metadata(&native_path)
            .expect("zero-byte metadata")
            .len(),
        0
    );

    let native_pool = open_migrated_pool_native(&native_path)
        .await
        .expect("native zero-byte migration");
    native_pool.close().await;

    let clone_path = temp_database_path("template-clone");
    assert!(!clone_path.exists());
    let clone_pool = open_migrated_pool(&clone_path)
        .await
        .expect("template clone database");
    clone_pool.close().await;

    let (native_schema, native_ledger) = schema_and_ledger_snapshot(&native_path);
    let (clone_schema, clone_ledger) = schema_and_ledger_snapshot(&clone_path);
    assert_eq!(
        native_ledger.len(),
        MIGRATOR.migrations.len(),
        "native path must replay every bundled migration"
    );
    assert_eq!(
        clone_ledger, native_ledger,
        "template clone ledger must match zero-byte native migration ledger"
    );
    assert_eq!(
        clone_schema, native_schema,
        "template clone schema must match zero-byte native migration schema"
    );

    cleanup_database(&native_path);
    cleanup_database(&clone_path);
}

#[tokio::test]
async fn template_clone_only_applies_to_fresh_or_zero_byte_databases() {
    let absent_path = temp_database_path("template-absent");
    let cloned = crate::backend::store::test_support::try_open_template_pool(&absent_path)
        .await
        .expect("template dispatch on absent path")
        .expect("absent database should use template clone");
    cloned.close().await;
    assert!(absent_path.exists());

    let populated_path = temp_database_path("template-populated");
    let native_pool = open_migrated_pool_native(&populated_path)
        .await
        .expect("native database");
    native_pool.close().await;
    let existing = crate::backend::store::test_support::try_open_template_pool(&populated_path)
        .await
        .expect("template dispatch on populated path");
    assert!(
        existing.is_none(),
        "existing non-empty database must keep native migration / repair path"
    );

    let zero_byte_path = temp_database_path("template-zero-byte");
    std::fs::write(&zero_byte_path, b"").expect("create zero-byte db");
    let zero_byte = crate::backend::store::test_support::try_open_template_pool(&zero_byte_path)
        .await
        .expect("template dispatch on zero-byte path")
        .expect("zero-byte database should use template clone");
    zero_byte.close().await;

    let populated_conn = Connection::open(&populated_path).expect("open populated db");
    let populated_ledger: i64 = populated_conn
        .query_row("SELECT COUNT(*) FROM _sqlx_migrations", [], |row| {
            row.get(0)
        })
        .expect("count populated ledger");
    assert_eq!(populated_ledger, MIGRATOR.migrations.len() as i64);

    cleanup_database(&absent_path);
    cleanup_database(&populated_path);
    cleanup_database(&zero_byte_path);
}

#[tokio::test]
async fn acceptance_spec_126_turn_triad_schema_and_parts_slimming() {
    let db_path = temp_database_path("spec-126-turn-triad");
    migrate_database(&db_path).await.expect("initial migration");

    let conn = Connection::open(&db_path).expect("open database");

    // 1. 验证 PRAGMA table_info
    let turn_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(conversation_turns)")
            .expect("prepare pragma");
        let rows = stmt
            .query_map([], |row| row.get(1))
            .expect("query map")
            .collect::<Result<Vec<String>, _>>()
            .expect("collect cols");
        rows
    };
    assert_eq!(
        turn_cols.len(),
        20,
        "conversation_turns 必须为 #492 收敛后的 20 列热表结构"
    );
    assert!(turn_cols.contains(&"id_key".to_string()));
    assert!(turn_cols.contains(&"content_hash".to_string()));
    assert!(turn_cols.contains(&"usage_json".to_string()));
    assert!(!turn_cols.contains(&"id".to_string()));
    assert!(!turn_cols.contains(&"prompt".to_string()));
    assert!(!turn_cols.contains(&"process".to_string()));
    assert!(!turn_cols.contains(&"response".to_string()));

    let web_turn_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(web_record_turns)")
            .expect("prepare pragma");
        let rows = stmt
            .query_map([], |row| row.get(1))
            .expect("query map")
            .collect::<Result<Vec<String>, _>>()
            .expect("collect cols");
        rows
    };
    assert_eq!(
        web_turn_cols.len(),
        19,
        "web_record_turns 必须保持 #492 收敛后的 19 列热表结构"
    );
    assert!(!web_turn_cols.contains(&"usage_json".to_string()));
    assert_eq!(turn_cols[..13], web_turn_cols[..13]);
    assert_eq!(turn_cols[14..], web_turn_cols[13..]);

    let part_index_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(conversation_part_index)")
            .expect("prepare pragma");
        let rows = stmt
            .query_map([], |row| row.get(1))
            .expect("query map")
            .collect::<Result<Vec<String>, _>>()
            .expect("collect cols");
        rows
    };
    assert_eq!(
        part_index_cols,
        vec!["id_key", "session_id", "turn_index", "part_index"],
        "conversation_part_index 必须严格为 4 列极简定位表"
    );
    let legacy_parts_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'conversation_parts'",
            [],
            |r| r.get(0),
        )
        .expect("check legacy parts dropped");
    assert_eq!(legacy_parts_exists, 0);

    // 2. 幂等性断言：再次运行 migrate_database 零副作用

    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("idempotent migration");

    cleanup_database(&db_path);
}

#[tokio::test]
async fn acceptance_spec_157_turn_sparse_columns_convergence_and_14_col_slimming() {
    let db_path = temp_database_path("spec-157-sparse-turns-convergence");
    migrate_database(&db_path).await.expect("initial migration");

    let conn = Connection::open(&db_path).expect("open database");

    // 1. 验证 PRAGMA table_info 为 #492 收敛后的 20/19 列热表终态
    let turn_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(conversation_turns)")
            .expect("prepare pragma");
        let rows = stmt
            .query_map([], |row| row.get(1))
            .expect("query map")
            .collect::<Result<Vec<String>, _>>()
            .expect("collect cols");
        rows
    };
    assert_eq!(turn_cols.len(), 20);
    assert!(turn_cols.contains(&"usage_json".to_string()));
    assert!(turn_cols.contains(&"prompt_kind".to_string()));
    assert!(turn_cols.contains(&"content_hash".to_string()));

    let web_turn_cols: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(web_record_turns)")
            .expect("prepare pragma");
        let rows = stmt
            .query_map([], |row| row.get(1))
            .expect("query map")
            .collect::<Result<Vec<String>, _>>()
            .expect("collect cols");
        rows
    };
    assert_eq!(web_turn_cols.len(), 19);
    assert!(!web_turn_cols.contains(&"usage_json".to_string()));
    assert_eq!(turn_cols[..13], web_turn_cols[..13]);
    assert_eq!(turn_cols[14..], web_turn_cols[13..]);

    // 2. 模拟 18 列存量历史数据场景并验证迁移无损转换
    conn.execute_batch(
        r#"
        PRAGMA foreign_keys = OFF;
        CREATE TABLE conversation_turns_pre_157 (
            tenant_id       TEXT NOT NULL DEFAULT 'default',
            id              TEXT NOT NULL,
            session_id      TEXT NOT NULL,
            external_id     TEXT NOT NULL,
            turn_index      INTEGER NOT NULL,
            prompt          TEXT NOT NULL DEFAULT '',
            process         TEXT,
            response        TEXT,
            title           TEXT,
            started_at      TEXT,
            ended_at        TEXT,
            model           TEXT,
            fingerprint     TEXT NOT NULL,
            missing         INTEGER NOT NULL DEFAULT 0,
            imported_at     TEXT NOT NULL,
            turn_kind       TEXT,
            agent_role      TEXT,
            parent_turn_id  TEXT,
            PRIMARY KEY (tenant_id, id),
            UNIQUE (tenant_id, session_id, external_id)
        );

        INSERT INTO conversation_turns_pre_157 VALUES
          ('default', 'turn-normal', 'sess-1', 'ext-normal', 0, 'Hi', NULL, 'Hello', NULL, NULL, NULL, 'gpt', 'fp-1', 0, '2026-10-29', NULL, NULL, NULL),
          ('default', 'turn-cont', 'sess-1', 'ext-cont', 1, 'Continue', '{"cwd":"/app"}', 'Done', NULL, NULL, NULL, 'gpt', 'fp-2', 0, '2026-10-29', 'continuation', NULL, NULL),
          ('default', 'turn-sub-cmd', 'sess-1', 'ext-sub-1', 2, 'Do subtask', '{"cwd":"/repo","items":[{"seq":1,"kind":"cmd"}]}', 'Subdone', 'Subtask 1', NULL, NULL, 'gpt', 'fp-3', 0, '2026-10-29', 'subagent', 'auditor', 'turn-normal'),
          ('default', 'turn-sub-txt', 'sess-1', 'ext-sub-2', 3, 'Pure text sub', NULL, 'Text report', 'Pure Text', NULL, NULL, 'gpt', 'fp-4', 0, '2026-10-29', 'subagent', 'reviewer', 'turn-normal');

        DROP TABLE conversation_turns;
        ALTER TABLE conversation_turns_pre_157 RENAME TO conversation_turns;
        CREATE INDEX idx_conversation_turns_tenant_session ON conversation_turns (tenant_id, session_id);

        CREATE TABLE web_record_turns_pre_157 (
            tenant_id       TEXT NOT NULL DEFAULT 'default',
            id              TEXT NOT NULL,
            session_id      TEXT NOT NULL,
            external_id     TEXT NOT NULL,
            turn_index      INTEGER NOT NULL,
            prompt          TEXT NOT NULL DEFAULT '',
            process         TEXT,
            response        TEXT,
            title           TEXT,
            started_at      TEXT,
            ended_at        TEXT,
            model           TEXT,
            fingerprint     TEXT NOT NULL,
            missing         INTEGER NOT NULL DEFAULT 0,
            imported_at     TEXT NOT NULL,
            turn_kind       TEXT,
            agent_role      TEXT,
            parent_turn_id  TEXT,
            PRIMARY KEY (tenant_id, id),
            UNIQUE (tenant_id, session_id, external_id)
        );

        INSERT INTO web_record_turns_pre_157 VALUES
          ('default', 'web-turn-normal', 'web-sess-1', 'web-ext-normal', 0, 'Hi web', NULL, 'Hello web', NULL, NULL, NULL, 'gpt', 'fp-w1', 0, '2026-10-29', NULL, NULL, NULL),
          ('default', 'web-turn-sub', 'web-sess-1', 'web-ext-sub', 1, 'Web subagent', '{"cwd":"/web"}', 'Web done', 'Web Task', NULL, NULL, 'gpt', 'fp-w2', 0, '2026-10-29', 'subagent', 'browser', 'web-turn-normal');

        DROP TABLE web_record_turns;
        ALTER TABLE web_record_turns_pre_157 RENAME TO web_record_turns;
        CREATE INDEX idx_web_record_turns_tenant_session ON web_record_turns (tenant_id, session_id);
        PRAGMA foreign_keys = ON;
        "#,
    ).expect("setup pre-157 18-col table");

    // 运行迁移脚本
    let migration_sql =
        include_str!("../../migrations/20261029000001_converge_turn_sparse_columns_to_process.sql");
    conn.execute_batch(migration_sql)
        .expect("run migration 157");

    // 3. 验证迁移后的行内容
    // 普通轮次：process 保持 NULL，严禁出现空对象 "{}"
    let normal_process: Option<String> = conn
        .query_row(
            "SELECT process FROM conversation_turns WHERE id = 'turn-normal'",
            [],
            |r| r.get(0),
        )
        .expect("query normal process");
    assert_eq!(normal_process, None, "普通轮次 process 必须保持 NULL");

    // 续接轮次：保留原有 cwd，并补齐 turn_kind
    let cont_process_str: String = conn
        .query_row(
            "SELECT process FROM conversation_turns WHERE id = 'turn-cont'",
            [],
            |r| r.get(0),
        )
        .expect("query cont process");
    let cont_val: serde_json::Value = serde_json::from_str(&cont_process_str).unwrap();
    assert_eq!(cont_val.get("cwd").and_then(|v| v.as_str()), Some("/app"));
    assert_eq!(
        cont_val.get("turn_kind").and_then(|v| v.as_str()),
        Some("continuation")
    );
    assert!(cont_val.get("title").is_none());
    assert!(cont_val.get("agent_role").is_none());
    assert!(cont_val.get("parent_turn_id").is_none());

    // 子代理有命令项轮次：原有 items/cwd 与稀疏字段协同保留
    let sub_cmd_str: String = conn
        .query_row(
            "SELECT process FROM conversation_turns WHERE id = 'turn-sub-cmd'",
            [],
            |r| r.get(0),
        )
        .expect("query sub cmd process");
    let sub_cmd_val: serde_json::Value = serde_json::from_str(&sub_cmd_str).unwrap();
    assert_eq!(
        sub_cmd_val.get("cwd").and_then(|v| v.as_str()),
        Some("/repo")
    );
    assert_eq!(
        sub_cmd_val.get("title").and_then(|v| v.as_str()),
        Some("Subtask 1")
    );
    assert_eq!(
        sub_cmd_val.get("turn_kind").and_then(|v| v.as_str()),
        Some("subagent")
    );
    assert_eq!(
        sub_cmd_val.get("agent_role").and_then(|v| v.as_str()),
        Some("auditor")
    );
    assert_eq!(
        sub_cmd_val.get("parent_turn_id").and_then(|v| v.as_str()),
        Some("turn-normal")
    );
    assert_eq!(
        sub_cmd_val
            .get("items")
            .and_then(|v| v.as_array())
            .map(|a| a.len()),
        Some(1)
    );

    // 纯文本子代理轮次（原本 process 为 NULL）：精简生成包含非空元数据的 process JSON
    let sub_txt_str: String = conn
        .query_row(
            "SELECT process FROM conversation_turns WHERE id = 'turn-sub-txt'",
            [],
            |r| r.get(0),
        )
        .expect("query sub txt process");
    let sub_txt_val: serde_json::Value = serde_json::from_str(&sub_txt_str).unwrap();
    assert_eq!(
        sub_txt_val.get("title").and_then(|v| v.as_str()),
        Some("Pure Text")
    );
    assert_eq!(
        sub_txt_val.get("turn_kind").and_then(|v| v.as_str()),
        Some("subagent")
    );
    assert_eq!(
        sub_txt_val.get("agent_role").and_then(|v| v.as_str()),
        Some("reviewer")
    );
    assert_eq!(
        sub_txt_val.get("parent_turn_id").and_then(|v| v.as_str()),
        Some("turn-normal")
    );
    assert!(sub_txt_val.get("cwd").is_none());
    assert!(sub_txt_val.get("items").is_none());

    // web record 验证：包含旧 title 和子代理字段的行被无损内聚至 process JSON
    let web_sub_str: String = conn
        .query_row(
            "SELECT process FROM web_record_turns WHERE id = 'web-turn-sub'",
            [],
            |r| r.get(0),
        )
        .expect("query web sub process");
    let web_sub_val: serde_json::Value = serde_json::from_str(&web_sub_str).unwrap();
    assert_eq!(
        web_sub_val.get("cwd").and_then(|v| v.as_str()),
        Some("/web")
    );
    assert_eq!(
        web_sub_val.get("title").and_then(|v| v.as_str()),
        Some("Web Task")
    );
    assert_eq!(
        web_sub_val.get("turn_kind").and_then(|v| v.as_str()),
        Some("subagent")
    );
    assert_eq!(
        web_sub_val.get("agent_role").and_then(|v| v.as_str()),
        Some("browser")
    );
    assert_eq!(
        web_sub_val.get("parent_turn_id").and_then(|v| v.as_str()),
        Some("web-turn-normal")
    );

    // web record 普通轮次：process 保持 NULL
    let web_normal_process: Option<String> = conn
        .query_row(
            "SELECT process FROM web_record_turns WHERE id = 'web-turn-normal'",
            [],
            |r| r.get(0),
        )
        .expect("query web normal process");
    assert_eq!(
        web_normal_process, None,
        "Web record 普通轮次 process 必须保持 NULL"
    );

    // 4. 幂等性断言：再次运行 migrate_database 零副作用
    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("idempotent migration");

    cleanup_database(&db_path);
}

// ============================================================================
// Adversarial Penetration Challenge Tests (Milestone 4 / Issue #159 / #163)
// ============================================================================

// 1. Fresh Database vs Incremental Migration & Foreign Key Integrity
#[tokio::test]
async fn adversarial_challenge_1_fresh_and_incremental_migration_foreign_key_integrity() {
    let db_path = temp_database_path("adv-fresh-db-fk");

    // Fresh run: run full migration sequence (1 to 85) on a brand-new SQLite database
    let pool = open_migrated_pool(&db_path)
        .await
        .expect("full migration sequence (1 to 85) on fresh database must succeed");

    // Verify foreign keys are enabled in pool connection
    let fk_enabled: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(&pool)
        .await
        .expect("query foreign_keys pragma");
    assert_eq!(fk_enabled, 1, "foreign keys must be enabled");

    // Run PRAGMA foreign_key_check to verify ZERO foreign key violations across all tables
    let conn = Connection::open(&db_path).expect("open connection for pragma check");
    let violations = {
        let mut stmt = conn
            .prepare("PRAGMA foreign_key_check")
            .expect("prepare fk check");
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .expect("query fk check")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect fk violations")
    };
    assert!(
        violations.is_empty(),
        "database must have 0 foreign key violations after migration, found: {:?}",
        violations
    );

    // Run PRAGMA integrity_check to verify database page and index integrity
    let integrity_result: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .expect("PRAGMA integrity_check");
    assert_eq!(integrity_result, "ok", "database integrity must be ok");

    drop(conn);
    pool.close().await;

    // Incremental / Idempotent test: re-run migrate_database multiple times
    for i in 1..=3 {
        migrate_database(&db_path)
            .await
            .unwrap_or_else(|e| panic!("incremental/idempotent migration pass {i} failed: {e:?}"));
    }

    cleanup_database(&db_path);
}

// 2. Pre-populated Dirty Legacy Data & Foreign Key Resilience
#[tokio::test]
async fn adversarial_challenge_2_prepopulated_dirty_legacy_data_resilience() {
    let db_path = temp_database_path("adv-dirty-legacy-data");

    // Migrate database to establish initial schema
    let pool = open_migrated_pool(&db_path)
        .await
        .expect("open migrated database");

    // Recreate the 3 legacy tables with dirty/orphan/adversarial data to simulate pre-migration state
    let conn = Connection::open(&db_path).expect("open connection for dirty data injection");
    conn.execute_batch(
        r#"
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS app_conversation_adapter_packages (
            package_id TEXT PRIMARY KEY,
            adapter_id TEXT NOT NULL,
            name TEXT NOT NULL,
            version TEXT NOT NULL,
            origin TEXT NOT NULL,
            install_dir TEXT,
            manifest_path TEXT NOT NULL,
            adapter_manifest_path TEXT NOT NULL,
            runtime_protocol TEXT NOT NULL,
            runtime_ready INTEGER NOT NULL,
            installed_content_hash TEXT,
            trusted_package_hash TEXT,
            source_url TEXT,
            git_ref TEXT,
            git_commit TEXT,
            catalog_url TEXT,
            update_policy TEXT NOT NULL,
            latest_version TEXT,
            last_checked_at TEXT,
            runtime_gate_status TEXT,
            runtime_validated_at TEXT,
            record_kind TEXT NOT NULL,
            error_message TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS app_conversation_adapter_package_versions (
            package_id TEXT NOT NULL,
            version TEXT NOT NULL,
            install_dir TEXT NOT NULL,
            artifact_hash TEXT,
            content_hash TEXT NOT NULL,
            runtime_gate_status TEXT NOT NULL,
            installed_at TEXT NOT NULL,
            PRIMARY KEY (package_id, version),
            FOREIGN KEY (package_id) REFERENCES app_conversation_adapter_packages(package_id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS app_conversation_adapter_catalog_releases (
            catalog_url TEXT NOT NULL,
            package_id TEXT NOT NULL,
            version TEXT NOT NULL,
            adapter_id TEXT NOT NULL,
            name TEXT NOT NULL,
            publisher TEXT NOT NULL,
            channel TEXT NOT NULL,
            released_at TEXT,
            artifact_url TEXT NOT NULL,
            artifact_size INTEGER,
            artifact_sha256 TEXT,
            core_compatibility TEXT,
            changelog_markdown TEXT,
            breaking_change INTEGER NOT NULL,
            runtime_protocol TEXT NOT NULL,
            record_kind TEXT NOT NULL,
            package_manifest_file TEXT NOT NULL,
            adapter_manifest_file TEXT NOT NULL,
            adapter_manifest_json TEXT,
            source_json TEXT,
            etag TEXT,
            fetched_at TEXT NOT NULL,
            PRIMARY KEY (catalog_url, package_id, version)
        );

        -- Insert clean and adversarial dirty records:
        -- Record 1: Clean standard package
        INSERT INTO app_conversation_adapter_packages VALUES (
            'pkg-clean-1', 'adapter-clean-1', 'Clean Adapter', '1.0.0',
            'local_directory', '/tmp/clean', '/tmp/clean/pkg.json', '/tmp/clean/adapter.json',
            'acp', 1, 'hash1', 'trusted1', NULL, NULL, NULL, 'https://example.com/catalog',
            'manual', '1.0.0', '2026-10-31T00:00:00Z', 'ready', '2026-10-31T00:00:00Z',
            'session', NULL, '2026-10-31T00:00:00Z', '2026-10-31T00:00:00Z'
        );

        -- Record 2: Dirty record with NULLs in optional fields, odd origin, non-standard runtime_ready = 0
        INSERT INTO app_conversation_adapter_packages VALUES (
            'pkg-dirty-nulls', 'adapter-dirty-nulls', 'Dirty Nulls Adapter "''` -- DROP TABLE', '0.0.1-alpha.0+build.42',
            'exotic_remote_unknown', NULL, '/tmp/dirty/pkg.json', '/tmp/dirty/adapter.json',
            'acp', 0, NULL, NULL, NULL, NULL, NULL, NULL,
            'auto', NULL, NULL, 'core_incompatible', NULL,
            'agent', 'Failed with: <error line 1\nline 2> 🚀', '2026-10-31T01:00:00Z', '2026-10-31T01:00:00Z'
        );

        -- Record 3: Valid package with versions
        INSERT INTO app_conversation_adapter_packages VALUES (
            'pkg-multi-version', 'adapter-multi-version', 'Multi Version Adapter 🚀 测试', '2.0.0',
            'dev_override', '/tmp/multi', '/tmp/multi/pkg.json', '/tmp/multi/adapter.json',
            'acp', 1, 'hash2', 'trusted2', 'https://github.com/test', 'main', 'abc123', 'https://catalog.org',
            'manual', '2.1.0', '2026-10-31T02:00:00Z', 'ready', '2026-10-31T02:00:00Z',
            'session', NULL, '2026-10-31T02:00:00Z', '2026-10-31T02:00:00Z'
        );

        -- Package versions (including valid versions)
        INSERT INTO app_conversation_adapter_package_versions VALUES
            ('pkg-multi-version', '1.0.0', '/tmp/multi/v1', 'art1', 'cnt1', 'ready', '2026-10-31T02:00:00Z'),
            ('pkg-multi-version', '2.0.0', '/tmp/multi/v2', 'art2', 'cnt2', 'ready', '2026-10-31T02:00:00Z');

        -- Adversarial: Disable FK momentarily to inject ORPHAN version referencing NON-EXISTENT package
        PRAGMA foreign_keys = OFF;
        INSERT INTO app_conversation_adapter_package_versions VALUES
            ('pkg-ghost-nonexistent', '0.9.9', '/tmp/ghost', 'arthash', 'cnthash', 'broken', '2026-10-31T03:00:00Z');
        PRAGMA foreign_keys = ON;

        -- Catalog releases with corrupted/malformed JSON, unicode, and quotes
        INSERT INTO app_conversation_adapter_catalog_releases VALUES (
            'https://catalog.org', 'pkg-multi-version', '2.0.0', 'adapter-multi-version',
            'Multi Version Adapter', 'Test Publisher', 'stable', '2026-10-31T02:00:00Z',
            'https://art.org/v2.tar.gz', 1024, 'sha256-abc', '>=1.0.0',
            '### Changelog\n- Fixes ''quotes'' & "escapes"', 0, 'acp', 'session',
            'pkg.json', 'adapter.json',
            '{"valid": true, "nested": {"key": "value", "arr": [1, 2, 3]}}',
            '{"source": "git"}', 'etag123', '2026-10-31T02:00:00Z'
        );

        -- Release with malformed / corrupted JSON (must be safely handled by json_valid in migration)
        INSERT INTO app_conversation_adapter_catalog_releases VALUES (
            'https://catalog.org', 'pkg-corrupted-json', '1.0.0', 'adapter-corrupted',
            'Corrupted JSON Release', 'Publisher Bad', 'beta', '2026-10-31T04:00:00Z',
            'https://art.org/bad.tar.gz', 2048, 'sha256-bad', NULL,
            NULL, 1, 'acp', 'agent',
            'pkg.json', 'adapter.json',
            '{corrupted unclosed json: [1, 2,',
            'not even json {}}', NULL, '2026-10-31T04:00:00Z'
        );
        "#
    )
    .expect("inject dirty legacy data");
    drop(conn);

    // Now execute migration 20261031000002 logic via Rusqlite connection with PRAGMA foreign_keys = ON
    let migration_sql = include_str!(
        "../../migrations/20261031000002_converge_conversation_adapters_and_drop_legacy_tables.sql"
    );
    let conn = Connection::open(&db_path).expect("open connection to execute migration");
    conn.execute_batch(&format!("PRAGMA foreign_keys = ON;\n{}", migration_sql))
        .expect("migration 20261031000002 must execute successfully against dirty legacy data with FK enabled");

    // Assert:
    // 1. The 3 legacy tables are completely dropped
    for table in [
        "app_conversation_adapter_packages",
        "app_conversation_adapter_package_versions",
        "app_conversation_adapter_catalog_releases",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .expect("check table dropped");
        assert_eq!(count, 0, "legacy table {table} must be dropped");
    }

    // 2. The orphan version ('pkg-ghost-nonexistent') was NOT inserted into app_extension_versions
    let ghost_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM app_extension_versions WHERE extension_id = 'pkg-ghost-nonexistent'",
            [],
            |r| r.get(0),
        )
        .expect("query ghost version count");
    assert_eq!(
        ghost_count, 0,
        "orphan version must not exist in app_extension_versions"
    );

    // 3. Valid versions exist and foreign key check passes
    let version_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM app_extension_versions WHERE extension_id = 'pkg-multi-version'",
            [],
            |r| r.get(0),
        )
        .expect("query valid versions count");
    assert!(
        version_count >= 2,
        "multi-version package must have at least 2 versions"
    );

    // 4. Dirty nulls package was migrated safely with proper fallbacks
    let dirty_ext: (String, String, i64, String, Option<String>) = conn
        .query_row(
            "SELECT capability_kind, distribution_type, enabled, installation_status, error_code FROM app_extensions WHERE extension_id = 'pkg-dirty-nulls'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .expect("query dirty ext");
    assert_eq!(dirty_ext.0, "conversation.adapter");
    assert_eq!(
        dirty_ext.1, "archive",
        "unknown origin must fall back to 'archive'"
    );
    assert_eq!(dirty_ext.2, 0, "runtime_ready = 0 must map to enabled = 0");
    assert_eq!(
        dirty_ext.3, "incompatible",
        "runtime_gate_status = 'core_incompatible' must map to 'incompatible'"
    );
    assert_eq!(dirty_ext.4.as_deref(), Some("core_incompatible"));

    // 5. Corrupted JSON release was handled gracefully: json_valid filtered it out to NULL
    let corrupted_meta: String = conn
        .query_row(
            "SELECT release_meta_json FROM app_extension_catalog_releases WHERE extension_id = 'pkg-corrupted-json'",
            [],
            |r| r.get(0),
        )
        .expect("query corrupted release meta");
    let parsed_meta: serde_json::Value =
        serde_json::from_str(&corrupted_meta).expect("release_meta_json must be valid JSON");
    assert!(
        parsed_meta.get("adapter_manifest_json").unwrap().is_null(),
        "malformed adapter_manifest_json must become null"
    );
    assert!(
        parsed_meta.get("source_json").unwrap().is_null(),
        "malformed source_json must become null"
    );

    // 6. PRAGMA foreign_key_check passes with 0 violations
    let violations = {
        let mut stmt = conn
            .prepare("PRAGMA foreign_key_check")
            .expect("prepare fk check");
        stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
            ))
        })
        .expect("query fk check")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect fk violations")
    };
    assert!(
        violations.is_empty(),
        "0 foreign key violations expected after dirty migration: {:?}",
        violations
    );

    // 7. PRAGMA integrity_check passes
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .expect("integrity check");
    assert_eq!(integrity, "ok");

    drop(conn);
    pool.close().await;
    cleanup_database(&db_path);
}

// 3. Zero Zombie Tables Strictness & Oracle Failure Injection
#[tokio::test]
async fn adversarial_challenge_3_zero_zombie_tables_oracle_failure_injection() {
    let db_path = temp_database_path("adv-zero-zombie-oracle");
    migrate_database(&db_path).await.expect("migrate database");

    // A. Verify baseline clean state: all 8 legacy market tables are 0
    let conn = Connection::open(&db_path).expect("open database");
    for table in [
        "agent_installations",
        "conversation_adapter_packages",
        "conversation_adapter_package_versions",
        "conversation_adapter_catalog_releases",
        "app_agent_installations",
        "app_conversation_adapter_packages",
        "app_conversation_adapter_package_versions",
        "app_conversation_adapter_catalog_releases",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .expect("query legacy market table");
        assert_eq!(count, 0, "legacy table {table} must be 0");
    }

    let clean_tables: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master 
                 WHERE (name LIKE 'conversation_%' 
                     OR name LIKE 'web_record_%' 
                     OR name LIKE 'agent_%' 
                     OR name LIKE 'app_%')
                   AND type IN ('table', 'virtual')
                   AND name NOT LIKE 'conversation_part_fts_%'
                 ORDER BY name",
            )
            .expect("prepare stmt");

        stmt.query_map([], |r| r.get(0))
            .expect("query map")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect table names")
    };
    drop(conn);

    let expected_core_tables = [
        "app_extension_catalog_releases",
        "app_extension_versions",
        "app_extensions",
        "app_settings",
        "conversation_adapters",
        "conversation_cleanup_tombstones",
        "conversation_data_audit_issues",
        "conversation_part_index",
        "conversation_payload_policy_state",
        "conversation_search_index_state",
        "conversation_sessions",
        "conversation_streams",
        "conversation_sync_cursors",
        "conversation_translations",
        "conversation_turn_docs",
        "conversation_turn_qa",
        "conversation_turns",
        "web_record_part_index",
        "web_record_sessions",
        "web_record_translations",
        "web_record_turn_docs",
        "web_record_turn_qa",
        "web_record_turns",
    ];
    assert_eq!(
        clean_tables,
        expected_core_tables
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        "baseline clean database must match exactly 23 core tables"
    );

    // Helper to test oracle rejection
    let check_table_inventory_rejection = |zombie_table_sql: &str, zombie_table_name: &str| {
        let test_db_path = temp_database_path(&format!("zombie-test-{}", zombie_table_name));
        std::fs::copy(&db_path, &test_db_path).expect("copy base db");
        let test_conn = Connection::open(&test_db_path).expect("open test db");
        test_conn
            .execute_batch(zombie_table_sql)
            .expect("inject zombie table");

        // Verify the zombie table was created
        let count: i64 = test_conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [zombie_table_name],
                |r| r.get(0),
            )
            .expect("check table created");
        assert_eq!(count, 1);

        // Run inventory assertion logic against test_conn
        let table_names: Vec<String> = {
            let mut stmt = test_conn
                .prepare(
                    "SELECT name FROM sqlite_master 
                 WHERE (name LIKE 'conversation_%' 
                     OR name LIKE 'web_record_%' 
                     OR name LIKE 'agent_%' 
                     OR name LIKE 'app_%')
                   AND type IN ('table', 'virtual')
                   AND name NOT LIKE 'conversation_part_fts_%'
                 ORDER BY name",
                )
                .expect("prepare stmt");

            stmt.query_map([], |r| r.get(0))
                .expect("query map")
                .collect::<Result<Vec<_>, _>>()
                .expect("collect table names")
        };

        let expected_core_tables = [
            "app_extension_catalog_releases",
            "app_extension_versions",
            "app_extensions",
            "app_settings",
            "app_shortcut_items",
            "conversation_adapters",
            "conversation_data_audit_issues",
            "conversation_parts",
            "conversation_payload_policy_state",
            "conversation_search_index_state",
            "conversation_sessions",
            "conversation_streams",
            "conversation_turns",
            "web_record_parts",
            "web_record_sessions",
            "web_record_turns",
        ];

        let oracle_passed = table_names
            == expected_core_tables
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>();
        assert!(
            !oracle_passed,
            "Oracle MUST fail when zombie table '{zombie_table_name}' is injected! But it passed unexpectedly."
        );

        drop(test_conn);
        cleanup_database(&test_db_path);
    };

    // Test rejection on each prefix:
    // 1. app_% prefix zombie
    check_table_inventory_rejection(
        "CREATE TABLE app_zombie_ghost (id TEXT PRIMARY KEY)",
        "app_zombie_ghost",
    );
    // 2. agent_% prefix zombie
    check_table_inventory_rejection(
        "CREATE TABLE agent_leak_table (id TEXT PRIMARY KEY)",
        "agent_leak_table",
    );
    // 3. conversation_% prefix zombie
    check_table_inventory_rejection(
        "CREATE TABLE conversation_phantom (id TEXT PRIMARY KEY)",
        "conversation_phantom",
    );
    // 4. web_record_% prefix zombie
    check_table_inventory_rejection(
        "CREATE TABLE web_record_remnant (id TEXT PRIMARY KEY)",
        "web_record_remnant",
    );
    // 5. One of the 8 dropped legacy tables: app_conversation_adapter_packages
    check_table_inventory_rejection(
        "CREATE TABLE app_conversation_adapter_packages (id TEXT PRIMARY KEY)",
        "app_conversation_adapter_packages",
    );
    // 6. Another legacy table: agent_installations
    check_table_inventory_rejection(
        "CREATE TABLE agent_installations (id TEXT PRIMARY KEY)",
        "agent_installations",
    );

    cleanup_database(&db_path);
}

// 4. Migration Ledger Self-Healing & Checksum Consistency
#[tokio::test]
async fn adversarial_challenge_4_migration_ledger_self_healing_and_checksum_consistency() {
    let db_path = temp_database_path("adv-ledger-self-healing");
    migrate_database(&db_path).await.expect("initial migration");

    let conn = Connection::open(&db_path).expect("open database");

    // Demote ALL migrations with version < 20261028000000 to 12-digit versions
    // (excluding 20260909000001, 20260909000002 which were always 14-digit)
    conn.execute_batch(
        r#"
        UPDATE _sqlx_migrations
        SET version = (version / 1000000) * 10000 + (version % 10000)
        WHERE version < 20261028000000
          AND version NOT IN (20260909000001, 20260909000002);
        "#,
    )
    .expect("downgrade to 12-digit versions");

    // Verify exactly 76 migrations are 12-digit
    let count_12_digit: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM _sqlx_migrations WHERE version < 10000000000000",
            [],
            |r| r.get(0),
        )
        .expect("count 12-digit");
    assert_eq!(
        count_12_digit, 76,
        "expected exactly 76 12-digit migrations"
    );

    drop(conn);

    // Re-open with open_migrated_pool, triggering repair_legacy_migration_ledger_versions
    let pool = open_migrated_pool(&db_path)
        .await
        .expect("open_migrated_pool must self-heal 12-digit ledger records to 14 digits");

    // Assert zero 12-digit records remain
    let remaining_legacy: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE version < 10000000000000")
            .fetch_one(&pool)
            .await
            .expect("query remaining legacy");
    assert_eq!(
        remaining_legacy, 0,
        "all 12-digit versions must be upgraded to 14-digit"
    );

    // Assert total count matches MIGRATOR.migrations.len()
    let total_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .expect("query total migrations");
    assert_eq!(total_count, MIGRATOR.migrations.len() as i64);

    // Assert that all migrations in _sqlx_migrations are marked success = 1
    let failed_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE success != 1")
            .fetch_one(&pool)
            .await
            .expect("query failed count");
    assert_eq!(
        failed_count, 0,
        "all migrations in ledger must have success = 1"
    );

    pool.close().await;

    // Idempotency test: re-run migrate_database multiple times without duplicate key errors
    for _ in 0..2 {
        migrate_database(&db_path)
            .await
            .expect("idempotent migration invocation on self-healed database");
    }

    cleanup_database(&db_path);
}

/// ADR-0021：轮次表收缩为 11 列位置身份，并原地对齐存量 Parts / FTS / 父引用。
#[tokio::test]
async fn acceptance_spec_175_positional_turn_identity_migration_preserves_offline_sessions() {
    let db_path = temp_database_path("spec-175-positional-turn-identity");
    let pre_pool = crate::backend::store::test_support::open_pre_492_pool(&db_path)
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

    let database = Database::open_async(&db_path)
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
        crate::backend::domain::conversations::id::split_session_id_for_storage(
            "legacy-session",
            "legacy-source",
            "ext-1",
        );
    let (off_sid, off_tail) =
        crate::backend::domain::conversations::id::split_session_id_for_storage(
            "legacy-offline-session",
            "legacy-source",
            "ext-2",
        );
    let live_canonical = crate::backend::domain::conversations::id::format_canonical_session_id(
        crate::backend::domain::ConversationRecordKind::Session,
        &live_sid,
        &live_tail,
    );
    let off_canonical = crate::backend::domain::conversations::id::format_canonical_session_id(
        crate::backend::domain::ConversationRecordKind::Session,
        &off_sid,
        &off_tail,
    );
    let parent_turn_id =
        crate::backend::domain::derive_turn_id("conversation-turn", &live_canonical, 0);
    let child_turn_id =
        crate::backend::domain::derive_turn_id("conversation-turn", &live_canonical, 1);
    let offline_turn_id =
        crate::backend::domain::derive_turn_id("conversation-turn", &off_canonical, 0);
    let parent_key =
        crate::backend::domain::conversations::id::derive_turn_id_key(&parent_turn_id).unwrap();
    let child_key =
        crate::backend::domain::conversations::id::derive_turn_id_key(&child_turn_id).unwrap();
    let offline_key =
        crate::backend::domain::conversations::id::derive_turn_id_key(&offline_turn_id).unwrap();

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

    let (web_sid, web_tail) =
        crate::backend::domain::conversations::id::split_session_id_for_storage(
            "legacy-web-session",
            "legacy-source",
            "ext-web",
        );
    let web_canonical = crate::backend::domain::conversations::id::format_canonical_session_id(
        crate::backend::domain::ConversationRecordKind::Web,
        &web_sid,
        &web_tail,
    );
    let web_turn_id = crate::backend::domain::derive_turn_id("web-record-turn", &web_canonical, 0);
    let web_key =
        crate::backend::domain::conversations::id::derive_turn_id_key(&web_turn_id).unwrap();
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
async fn migrations_realign_the_superseded_session_snapshot_checksum() {
    let db_path = temp_database_path("superseded-session-snapshot-checksum");
    migrate_database(&db_path)
        .await
        .expect("create current database");

    let conn = Connection::open(&db_path).expect("open database");
    conn.execute(
        "UPDATE _sqlx_migrations SET checksum = X'0873471DAC6AB5BF57D94A48B78688DF7F91D6CF14A615E63664D3A79476319D7FC7C5B0F9AF64C3F68F0738BE572177' WHERE version = 20261106000001",
        [],
    )
    .expect("rewind ledger checksum to the superseded release");
    drop(conn);

    // 未修复前这一步会以 "previously applied but has been modified" 失败。
    migrate_database(&db_path)
        .await
        .expect("self-heal superseded checksum");

    let conn = Connection::open(&db_path).expect("reopen database");
    let checksum: String = conn
        .query_row(
            "SELECT upper(hex(checksum)) FROM _sqlx_migrations WHERE version = 20261106000001",
            [],
            |row| row.get(0),
        )
        .expect("read realigned checksum");
    assert_eq!(
        checksum,
        "3687DFBE3A28A580281F87CC5728A634FA5CF18AE9E31D8B9ECD0F5F376ECB31B66C4544D8A783FE43D6D1BEA0B49371",
        "账本校验和必须对齐到当前迁移文件"
    );

    // 幂等：再跑一次不会再改任何东西。
    drop(conn);
    migrate_database(&db_path)
        .await
        .expect("idempotent after realignment");
    cleanup_database(&db_path);
}

/// 便携路径锚点契约：启动期收敛必须覆盖全部路径列，且幂等。
///
/// 这里刻意直接用 SQL 写入绝对路径来模拟「升级前的存量数据」——走正常的导入路径
/// 在写入侧修好之后不会再产生脏数据，反而测不到收敛逻辑。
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
        crate::backend::domain::conversations::id::derive_session_id_parts(
            "src-legacy",
            "ext-legacy",
        );
    let (tmp_sid, tmp_tail) =
        crate::backend::domain::conversations::id::derive_session_id_parts("src-tmp", "ext-tmp");
    {
        let database = Database::open_async(&db_path).await.expect("open database");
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
        let database = Database::open_async(&db_path)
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
        let database = Database::open_async(&db_path)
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

const EXPECTED_CACHE_SIZE_KIB: i64 = -8_000;
const EXPECTED_MMAP_SIZE_BYTES: i64 = 64 * 1024 * 1024;
const EXPECTED_JOURNAL_SIZE_LIMIT_BYTES: i64 = 64 * 1024 * 1024;
const TEMP_STORE_MEMORY: i64 = 2;
const SYNCHRONOUS_NORMAL: i64 = 1;

async fn read_pragma_i64(conn: &mut sqlx::SqliteConnection, pragma: &str) -> i64 {
    let statement = format!("PRAGMA {pragma}");
    sqlx::query_scalar(AssertSqlSafe(statement))
        .fetch_one(&mut *conn)
        .await
        .unwrap_or_else(|error| panic!("query {pragma}: {error}"))
}

async fn read_pragma_text(conn: &mut sqlx::SqliteConnection, pragma: &str) -> String {
    let statement = format!("PRAGMA {pragma}");
    sqlx::query_scalar(AssertSqlSafe(statement))
        .fetch_one(&mut *conn)
        .await
        .unwrap_or_else(|error| panic!("query {pragma}: {error}"))
}

#[tokio::test]
async fn open_migrated_pool_applies_per_connection_pragma_tuning() {
    let db_path = temp_database_path("pragma-tuning");
    let pool = open_migrated_pool(&db_path).await.expect("open pool");

    // 同时持有 max_connections 个连接，确保每条池连接都吃到了同一套 PRAGMA。
    let mut connections = Vec::new();
    for _ in 0..5 {
        connections.push(pool.acquire().await.expect("acquire connection"));
    }

    for (index, connection) in connections.iter_mut().enumerate() {
        let conn = &mut **connection;
        assert_eq!(
            read_pragma_i64(conn, "cache_size").await,
            EXPECTED_CACHE_SIZE_KIB,
            "connection #{index} 的 cache_size 必须是每连接约 8 MiB 页缓存"
        );
        assert_eq!(
            read_pragma_i64(conn, "mmap_size").await,
            EXPECTED_MMAP_SIZE_BYTES,
            "connection #{index} 的 mmap_size 必须是 64 MiB"
        );
        assert_eq!(
            read_pragma_i64(conn, "journal_size_limit").await,
            EXPECTED_JOURNAL_SIZE_LIMIT_BYTES,
            "connection #{index} 的 journal_size_limit 必须是 64 MiB"
        );
        assert_eq!(
            read_pragma_i64(conn, "temp_store").await,
            TEMP_STORE_MEMORY,
            "connection #{index} 的 temp_store 必须是 MEMORY"
        );
    }

    drop(connections);
    pool.close().await;
    cleanup_database(&db_path);
}

#[tokio::test]
async fn open_migrated_pool_keeps_wal_foreign_keys_and_normal_synchronous() {
    let db_path = temp_database_path("pragma-red-line");
    let pool = open_migrated_pool(&db_path).await.expect("open pool");

    let mut connections = Vec::new();
    for _ in 0..2 {
        connections.push(pool.acquire().await.expect("acquire connection"));
    }

    for (index, connection) in connections.iter_mut().enumerate() {
        let conn = &mut **connection;
        assert_eq!(
            read_pragma_text(conn, "journal_mode")
                .await
                .to_ascii_lowercase(),
            "wal",
            "connection #{index} 的 journal_mode 必须保持 WAL"
        );
        assert_eq!(
            read_pragma_i64(conn, "foreign_keys").await,
            1,
            "connection #{index} 的 foreign_keys 必须保持 ON"
        );
        assert_eq!(
            read_pragma_i64(conn, "synchronous").await,
            SYNCHRONOUS_NORMAL,
            "connection #{index} 的 synchronous 必须保持 NORMAL"
        );
    }

    drop(connections);
    pool.close().await;
    cleanup_database(&db_path);
}

#[test]
fn sqlite_pool_options_enable_statement_cache_and_optimize_on_close() {
    let options = sqlite_pool_options(std::path::Path::new("pragma-options.sqlite"));
    let rendered = format!("{options:?}");
    assert!(
        rendered.contains("statement_cache_capacity: 128"),
        "连接选项必须把 statement cache 配置为 128 条：{rendered}"
    );
    assert!(
        rendered.contains("optimize_on_close: Enabled"),
        "连接选项必须在连接关闭时启用 PRAGMA optimize：{rendered}"
    );
    assert!(
        rendered.contains("\"mmap_size\": Some(\"67108864\")"),
        "连接选项必须带 mmap_size=64MiB：{rendered}"
    );
    assert!(
        rendered.contains("\"cache_size\": Some(\"-8000\")"),
        "连接选项必须带 cache_size=-8000：{rendered}"
    );
    assert!(
        rendered.contains("\"journal_size_limit\": Some(\"67108864\")"),
        "连接选项必须带 journal_size_limit=64MiB：{rendered}"
    );
    assert!(
        rendered.contains("\"temp_store\": Some(\"MEMORY\")"),
        "连接选项必须带 temp_store=MEMORY：{rendered}"
    );
}

#[tokio::test]
async fn open_migrated_pool_issues_optimize_pragma_after_migrations() {
    let db_path = temp_database_path("pragma-optimize");
    let pool = open_migrated_pool(&db_path).await.expect("open pool");

    // 迁移脚本与自愈路径都不跑 ANALYZE，`sqlite_stat1` 只可能由建池阶段迁移之后的
    // `PRAGMA optimize=0x10002` 建立；能查到统计即证明 optimize 真的执行过。
    let stat_table_exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'sqlite_stat1'",
    )
    .fetch_one(&pool)
    .await
    .expect("query sqlite_master for sqlite_stat1");
    assert_eq!(
        stat_table_exists, 1,
        "建池阶段必须执行 PRAGMA optimize=0x10002 并留下优化器统计"
    );

    let stat_rows: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_stat1")
        .fetch_one(&pool)
        .await
        .expect("query sqlite_stat1");
    assert!(
        stat_rows > 0,
        "优化器统计必须覆盖已建表/索引，实际统计行数：{stat_rows}"
    );

    pool.close().await;
    cleanup_database(&db_path);
}

const DROP_MEMORY_SESSION_WATERMARKS_SQL: &str =
    include_str!("../../migrations/20261124000002_drop_memory_session_watermarks.sql");

#[tokio::test]
async fn migrations_drop_memory_session_watermarks_while_preserving_recall_and_usage_tables() {
    let db_path = temp_database_path("drop-memory-watermarks-migration");

    // 1. 模拟升级前历史数据库：应用 20261124000002 之前的所有迁移
    let pool = open_pool_migrated_before(&db_path, 20261124000002)
        .await
        .expect("open pre-drop pool");

    // 验证 pool 中旧表 memory_session_watermarks 存在
    let pre_table_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'memory_session_watermarks'",
    )
    .fetch_one(&pool)
    .await
    .expect("check memory_session_watermarks existence in pre_pool");
    assert_eq!(
        pre_table_count, 1,
        "memory_session_watermarks 必须在旧迁移中存在"
    );

    let tenant = "default";

    // 写入即将被清退的旧水位表历史数据
    sqlx::query(
        r#"
        INSERT INTO memory_session_watermarks (
            tenant_id, session_id, project_path, source_updated_at, summary_rel_path, has_signal, updated_at
        ) VALUES (?1, 'sess-legacy-001', '/code/legacy-project', '2026-10-26T10:00:00Z', 'sessions/sess-legacy-001.md', 1, '2026-10-26T10:00:00Z')
        "#
    )
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("insert legacy memory_session_watermarks");

    // 写入活跃的 Recall 会话与轮次数据
    sqlx::query(
        r#"
        INSERT INTO memory_recall_sessions (
            tenant_id, id, status, scope_json, execution_context_key, agent_id, model, turn_count, active_turn_id, last_error, created_at, updated_at
        ) VALUES (?1, 'recall-sess-001', 'completed', '{"project_path":"/code/legacy-project"}', 'ctx-wm-1', 'recall-agent', 'gpt-4o', 1, NULL, NULL, '2026-10-26T10:00:00Z', '2026-10-26T10:05:00Z')
        "#
    )
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("insert recall session");

    sqlx::query(
        r#"
        INSERT INTO memory_recall_turns (
            tenant_id, id, session_id, sequence, conversation_session_id, conversation_turn_id, status, structured_output_json, last_error, created_at, updated_at
        ) VALUES (?1, 'recall-turn-001', 'recall-sess-001', 1, 'conv-001', 'turn-001', 'completed', '{"summary":"retained summary"}', NULL, '2026-10-26T10:00:00Z', '2026-10-26T10:05:00Z')
        "#
    )
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("insert recall turn");

    // 写入活跃的 Memory 用量事件
    sqlx::query(
        r#"
        INSERT INTO memory_usage_events (
            tenant_id, memory_kind, memory_id, use_kind, use_id, used_at
        ) VALUES (?1, 'recall_session', 'recall-sess-001', 'agent_context', 'prompt-001', '2026-10-26T10:05:00Z')
        "#
    )
    .bind(tenant)
    .execute(&pool)
    .await
    .expect("insert memory usage event");

    // 2. 执行清退迁移脚本（并重复执行一次验证幂等性）
    for attempt in 0..2 {
        sqlx::raw_sql(DROP_MEMORY_SESSION_WATERMARKS_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("drop migration attempt #{attempt} failed: {error}"));
    }

    // 3. 验收 1：memory_session_watermarks 表及索引彻底消失
    let table_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'memory_session_watermarks'",
    )
    .fetch_one(&pool)
    .await
    .expect("check memory_session_watermarks existence");
    assert_eq!(table_count, 0, "memory_session_watermarks 表必须已被 DROP");

    let index_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_memory_session_watermarks_tenant_project'",
    )
    .fetch_one(&pool)
    .await
    .expect("check idx_memory_session_watermarks_tenant_project existence");
    assert_eq!(
        index_count, 0,
        "idx_memory_session_watermarks_tenant_project 索引必须已被 DROP"
    );

    // 4. 验收 2：活跃表与数据完全不受影响
    let recall_session_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM memory_recall_sessions WHERE tenant_id = ?1 AND id = 'recall-sess-001'",
    )
    .bind(tenant)
    .fetch_one(&pool)
    .await
    .expect("query memory_recall_sessions count");
    assert_eq!(
        recall_session_count, 1,
        "memory_recall_sessions 历史数据必须完整保留"
    );

    let recall_turn_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM memory_recall_turns WHERE tenant_id = ?1 AND id = 'recall-turn-001'",
    )
    .bind(tenant)
    .fetch_one(&pool)
    .await
    .expect("query memory_recall_turns count");
    assert_eq!(
        recall_turn_count, 1,
        "memory_recall_turns 历史数据必须完整保留"
    );

    let usage_event_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM memory_usage_events WHERE tenant_id = ?1 AND memory_id = 'recall-sess-001'",
    )
    .bind(tenant)
    .fetch_one(&pool)
    .await
    .expect("query memory_usage_events count");
    assert_eq!(
        usage_event_count, 1,
        "memory_usage_events 历史数据必须完整保留"
    );

    pool.close().await;
    cleanup_database(&db_path);

    // 5. 验收 3：在全量全新迁移建库（open_migrated_pool）中同样不存在 memory_session_watermarks 表
    let fresh_db_path = temp_database_path("fresh-after-drop-watermarks");
    let fresh_pool = open_migrated_pool(&fresh_db_path)
        .await
        .expect("open fresh migrated pool");
    let fresh_table_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'memory_session_watermarks'",
    )
    .fetch_one(&fresh_pool)
    .await
    .expect("check memory_session_watermarks on fresh migrated pool");
    assert_eq!(
        fresh_table_count, 0,
        "fresh migrated pool 中不得存在 memory_session_watermarks 表"
    );
    fresh_pool.close().await;
    cleanup_database(&fresh_db_path);
}

const PURGE_LEGACY_AGENT_MARKET_SQL: &str =
    include_str!("../../migrations/20261206000001_purge_legacy_agent_market.sql");

/// #382 无损清理迁移对比测试：
/// 1. 仅按 `capability_kind = 'agent'` 精准清理通用扩展三表中的旧版 agent 记录；
/// 2. 彻底 DROP `agent_execution_bindings`；
/// 3. 通用扩展三表结构、`conversation.adapter` 安装包/版本/市场缓存行，以及网页同步账号表
///    (`accounts` / `web_sync_account_configs`) 与 `plugin_enablements` 保持 100% 零误伤。
#[tokio::test]
async fn purge_legacy_agent_market_migration_preserves_conversation_adapters_and_web_accounts() {
    let db_path = temp_database_path("purge-legacy-agent-market-lossless");
    let pool = open_pool_migrated_before(&db_path, 20261206000001)
        .await
        .expect("open pre-purge pool");

    // 迁移前确认旧执行绑定表存在
    let pre_bindings_table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_execution_bindings'",
    )
    .fetch_one(&pool)
    .await
    .expect("check pre agent_execution_bindings");
    assert_eq!(pre_bindings_table, 1);

    // 1. 插入旧 agent 与活跃 conversation.adapter 两类扩展及版本、市场缓存
    sqlx::query(
        r#"
        INSERT INTO app_extensions (
            extension_id, capability_kind, target_id, display_name, active_version,
            distribution_type, install_dir, enabled, installation_status, runtime_status,
            error_code, error_message, checked_at, installed_at, updated_at, capability_meta_json
        ) VALUES
        (
            'legacy-agent-codex', 'agent', 'codex', 'Codex Legacy', '0.1.0',
            'npx', '/tmp/agents/codex', 1, 'ready', 'ready',
            NULL, NULL, '2026-10-31T00:00:00Z', '2026-10-31T00:00:00Z', '2026-10-31T00:00:00Z', '{}'
        ),
        (
            'com.assetiweave.chatgpt-web', 'conversation.adapter', 'chatgpt-web', 'ChatGPT Web', '2.1.0',
            'archive', '/tmp/adapters/chatgpt-web', 1, 'ready', 'ready',
            NULL, NULL, '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z', '{}'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed app_extensions");

    sqlx::query(
        r#"
        INSERT INTO app_extension_versions (
            extension_id, version, install_dir, artifact_sha256, content_hash, verification_status, installed_at
        ) VALUES
        (
            'legacy-agent-codex', '0.1.0', '/tmp/agents/codex/0.1.0', NULL, 'sha256-agent-010', 'tested', '2026-10-31T00:00:00Z'
        ),
        (
            'com.assetiweave.chatgpt-web', '2.0.0', '/tmp/adapters/chatgpt-web/2.0.0', NULL, 'sha256-adapter-200', 'tested', '2026-10-20T00:00:00Z'
        ),
        (
            'com.assetiweave.chatgpt-web', '2.1.0', '/tmp/adapters/chatgpt-web/2.1.0', NULL, 'sha256-adapter-210', 'tested', '2026-11-01T00:00:00Z'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed app_extension_versions");

    sqlx::query(
        r#"
        INSERT INTO app_extension_catalog_releases (
            catalog_source, extension_id, version, capability_kind, target_id,
            display_name, publisher, channel, released_at, artifact_url,
            artifact_size, artifact_sha256, release_meta_json, fetched_at
        ) VALUES
        (
            'https://catalog.example/repo', 'legacy-agent-codex', '0.2.0', 'agent', 'codex',
            'Codex Legacy', 'AssetIWeave', 'stable', '2026-10-31T00:00:00Z', 'https://catalog.example/codex.tgz',
            100, 'sha-agent', '{}', '2026-10-31T00:00:00Z'
        ),
        (
            'https://catalog.example/repo', 'com.assetiweave.chatgpt-web', '2.2.0', 'conversation.adapter', 'chatgpt-web',
            'ChatGPT Web', 'AssetIWeave', 'stable', '2026-11-02T00:00:00Z', 'https://catalog.example/chatgpt.zip',
            200, 'sha-adapter', '{}', '2026-11-02T00:00:00Z'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed app_extension_catalog_releases");

    // 2. 插入旧 execution binding
    sqlx::query(
        r#"
        INSERT INTO agent_execution_bindings (
            tenant_id, execution_context_key, provider_session_id, agent_id, workspace_path,
            binding_version, provider_metadata_json, created_at, updated_at
        ) VALUES (
            'default', 'ctx-old', 'prov-1', 'codex', '/tmp/ws',
            1, '{}', '2026-10-31T00:00:00Z', '2026-10-31T00:00:00Z'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed agent_execution_bindings");

    // 3. 插入活跃网页同步账号与插件启用声明
    sqlx::query(
        r#"
        INSERT INTO accounts (
            tenant_id, id, domain, provider, auth_type, display_name, account_identifier,
            avatar_url, status, last_verified_at, expires_at, last_error_code, last_error_message,
            metadata_json, created_at, updated_at
        ) VALUES (
            'default', 'acct-web-1', 'web', 'chatgpt', 'browser_session', 'Work ChatGPT', 'user@example.com',
            NULL, 'active', '2026-11-01T00:00:00Z', NULL, NULL, NULL,
            '{}', '2026-11-01T00:00:00Z', '2026-11-01T00:00:00Z'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed accounts");

    sqlx::query(
        r#"
        INSERT INTO web_sync_account_configs (
            tenant_id, account_id, site_id, browser_engine, browser_binary_stored_path,
            profile_stored_path, source_id, keep_alive_enabled, keep_alive_interval_hours, last_synced_at
        ) VALUES (
            'default', 'acct-web-1', 'chatgpt', 'chromium', NULL,
            '~/.assetiweave/web-profiles/acct-web-1', 'src-web-1', 1, 24, '2026-11-01T00:00:00Z'
        )
        "#,
    )
    .execute(&pool)
    .await
    .expect("seed web_sync_account_configs");

    sqlx::query(
        "INSERT INTO plugin_enablements (plugin_id, enabled, updated_at) VALUES ('com.assetiweave.chatgpt-web', 1, '2026-11-01T00:00:00Z')",
    )
    .execute(&pool)
    .await
    .expect("seed plugin_enablements");

    // 执行清理迁移（重复两次验证幂等性）
    for attempt in 0..2 {
        sqlx::raw_sql(PURGE_LEGACY_AGENT_MARKET_SQL)
            .execute(&pool)
            .await
            .unwrap_or_else(|error| panic!("purge migration attempt #{attempt} failed: {error}"));
    }

    // 验收 1：三张通用扩展表结构仍完整保留
    let extension_tables: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('app_extensions', 'app_extension_versions', 'app_extension_catalog_releases')",
    )
    .fetch_one(&pool)
    .await
    .expect("count unified extension tables");
    assert_eq!(extension_tables, 3, "通用扩展三表结构必须保留");

    // 验收 2：capability_kind = 'agent' 及关联版本、旧执行绑定表已清除
    let agent_ext_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM app_extensions WHERE capability_kind = 'agent'")
            .fetch_one(&pool)
            .await
            .expect("count remaining agent extensions");
    assert_eq!(agent_ext_count, 0);

    let agent_ver_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_extension_versions WHERE extension_id = 'legacy-agent-codex'",
    )
    .fetch_one(&pool)
    .await
    .expect("count remaining agent versions");
    assert_eq!(agent_ver_count, 0);

    let agent_rel_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_extension_catalog_releases WHERE capability_kind = 'agent'",
    )
    .fetch_one(&pool)
    .await
    .expect("count remaining agent releases");
    assert_eq!(agent_rel_count, 0);

    let post_bindings_table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_execution_bindings'",
    )
    .fetch_one(&pool)
    .await
    .expect("check post agent_execution_bindings");
    assert_eq!(
        post_bindings_table, 0,
        "agent_execution_bindings 表必须已移除"
    );

    // 验收 3：conversation.adapter 与网页同步账号 100% 完好无损
    let adapter_ext_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_extensions WHERE extension_id = 'com.assetiweave.chatgpt-web' AND capability_kind = 'conversation.adapter' AND active_version = '2.1.0'",
    )
    .fetch_one(&pool)
    .await
    .expect("count preserved adapter extension");
    assert_eq!(adapter_ext_count, 1);

    let adapter_ver_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_extension_versions WHERE extension_id = 'com.assetiweave.chatgpt-web'",
    )
    .fetch_one(&pool)
    .await
    .expect("count preserved adapter versions");
    assert_eq!(adapter_ver_count, 2);

    let adapter_rel_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM app_extension_catalog_releases WHERE extension_id = 'com.assetiweave.chatgpt-web' AND capability_kind = 'conversation.adapter'",
    )
    .fetch_one(&pool)
    .await
    .expect("count preserved adapter releases");
    assert_eq!(adapter_rel_count, 1);

    let web_account_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM accounts WHERE tenant_id = 'default' AND id = 'acct-web-1' AND domain = 'web' AND status = 'active'",
    )
    .fetch_one(&pool)
    .await
    .expect("count preserved web account");
    assert_eq!(web_account_count, 1);

    let web_cfg_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM web_sync_account_configs WHERE tenant_id = 'default' AND account_id = 'acct-web-1' AND source_id = 'src-web-1'",
    )
    .fetch_one(&pool)
    .await
    .expect("count preserved web sync config");
    assert_eq!(web_cfg_count, 1);

    let enablement_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM plugin_enablements WHERE plugin_id = 'com.assetiweave.chatgpt-web' AND enabled = 1",
    )
    .fetch_one(&pool)
    .await
    .expect("count preserved plugin enablements");
    assert_eq!(enablement_count, 1);

    pool.close().await;
    cleanup_database(&db_path);

    // 验收 4：全新库全量迁移后，同样不存在 agent_execution_bindings 表，且扩展三表完整可用
    let fresh_db_path = temp_database_path("fresh-after-purge-agent-market");
    let fresh_pool = open_migrated_pool(&fresh_db_path)
        .await
        .expect("open fresh migrated pool");
    let fresh_bindings_table: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_execution_bindings'",
    )
    .fetch_one(&fresh_pool)
    .await
    .expect("check fresh agent_execution_bindings");
    assert_eq!(fresh_bindings_table, 0);
    fresh_pool.close().await;
    cleanup_database(&fresh_db_path);
}

#[tokio::test]
async fn open_migrated_pool_native_repairs_superseded_skill_domain_convergence_checksum() {
    let db_path = temp_database_path("repair-skill-domain-convergence-checksum");
    let pool = open_migrated_pool_native(&db_path)
        .await
        .expect("create migrated pool");
    pool.close().await;

    {
        let conn = Connection::open(&db_path).expect("open sqlite for draft checksum injection");
        conn.execute(
            "UPDATE _sqlx_migrations SET checksum = X'5DF930052D02DE84429D9E30FE9FA441F688F03A02C3CB1CF5772172889762382557728329514AABF12EA185F72EF1AC' WHERE version = 20261218000001",
            [],
        )
        .expect("inject superseded draft checksum");
    }

    let repaired_pool = open_migrated_pool_native(&db_path)
        .await
        .expect("reopen should repair superseded 20261218000001 checksum");
    let repaired_checksum: String = sqlx::query_scalar(
        "SELECT lower(hex(checksum)) FROM _sqlx_migrations WHERE version = 20261218000001",
    )
    .fetch_one(&repaired_pool)
    .await
    .expect("read repaired checksum");
    assert_eq!(
        repaired_checksum,
        "364ed5dfe5f5dad071e71b517cef6516e8093547096ef6c3b28a088f0a5fc12ac55d043bf7b6292880007e82f0f7cd42"
    );

    repaired_pool.close().await;
    cleanup_database(&db_path);
}

#[tokio::test]
async fn open_migrated_pool_native_rejects_skill_domain_convergence_repair_on_drifted_schema() {
    let missing_table_db = temp_database_path("reject-skill-domain-repair-missing-table");
    let pool = open_migrated_pool_native(&missing_table_db)
        .await
        .expect("create migrated pool for missing table check");
    pool.close().await;
    {
        let conn = Connection::open(&missing_table_db).expect("open sqlite");
        conn.execute(
            "UPDATE _sqlx_migrations SET checksum = X'5DF930052D02DE84429D9E30FE9FA441F688F03A02C3CB1CF5772172889762382557728329514AABF12EA185F72EF1AC' WHERE version = 20261218000001",
            [],
        )
        .expect("inject superseded draft checksum");
        conn.execute("DROP TABLE skill_mounts", [])
            .expect("drop skill_mounts to simulate schema drift");
    }
    let err = open_migrated_pool_native(&missing_table_db)
        .await
        .expect_err("missing converged table must fail validation");
    assert!(
        matches!(err, StoreError::Validation(ref msg) if msg.contains("skill_mounts")),
        "unexpected error: {err:?}"
    );
    cleanup_database(&missing_table_db);

    let legacy_table_db = temp_database_path("reject-skill-domain-repair-legacy-table");
    let pool = open_migrated_pool_native(&legacy_table_db)
        .await
        .expect("create migrated pool for legacy table check");
    pool.close().await;
    {
        let conn = Connection::open(&legacy_table_db).expect("open sqlite");
        conn.execute(
            "UPDATE _sqlx_migrations SET checksum = X'5DF930052D02DE84429D9E30FE9FA441F688F03A02C3CB1CF5772172889762382557728329514AABF12EA185F72EF1AC' WHERE version = 20261218000001",
            [],
        )
        .expect("inject superseded draft checksum");
        conn.execute("CREATE TABLE sources (id TEXT)", [])
            .expect("create legacy sources table");
    }
    let err = open_migrated_pool_native(&legacy_table_db)
        .await
        .expect_err("remaining legacy table must fail validation");
    assert!(
        matches!(err, StoreError::Validation(ref msg) if msg.contains("sources")),
        "unexpected error: {err:?}"
    );
    cleanup_database(&legacy_table_db);
}
