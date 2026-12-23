use super::*;
use crate::domain::id::{
    derive_part_id, derive_session_id_parts, derive_turn_id, format_canonical_session_id,
    parse_canonical_session_id_parts,
};
use crate::domain::stream_id::{
    CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID, LEGACY_POLLUTED_CHATGPT_WEB_SOURCE_ID,
};
use crate::domain::ConversationRecordKind;
use crate::maintenance::migration_hook::ConversationsMigrationHook;
use crate::store::three_tier::turn_io::load_session_turns_hydrated_sqlx;
use asset_core::db::database::{connect_pool, MIGRATOR};
use asset_core::db::{
    open_migrated_database_with_hooks, DatabasePoolProfile, SourceIdRebindHook, StoreError,
    StoreResult,
};

struct TestWebSyncSourceRebindHook;

#[async_trait::async_trait]
impl SourceIdRebindHook for TestWebSyncSourceRebindHook {
    async fn on_chatgpt_sources_rebound(
        &self,
        conn: &mut sqlx::SqliteConnection,
        old_source_ids: &std::collections::HashSet<String>,
        canonical_source_id: &str,
    ) -> StoreResult<Option<asset_core::contracts::StateDomain>> {
        let mut updated = 0u64;
        for old_source_id in old_source_ids {
            updated += sqlx::query(
                "UPDATE web_sync_account_configs SET source_id = ?1 \
                 WHERE site_id = 'chatgpt-web' AND source_id = ?2",
            )
            .bind(canonical_source_id)
            .bind(old_source_id)
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?
            .rows_affected();
        }
        Ok((updated > 0).then_some(asset_core::contracts::StateDomain::Accounts))
    }
}

async fn apply_migrations_before_492(pool: &SqlitePool) {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _sqlx_migrations ( \
            version BIGINT PRIMARY KEY, \
            description TEXT NOT NULL, \
            installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, \
            success BOOLEAN NOT NULL, \
            checksum BLOB NOT NULL, \
            execution_time BIGINT NOT NULL \
        )",
    )
    .execute(pool)
    .await
    .unwrap();
    for m in MIGRATOR.iter() {
        if m.version >= MIGRATION_VERSION_492 {
            continue;
        }
        sqlx::raw_sql(AssertSqlSafe(m.sql.as_ref()))
            .execute(pool)
            .await
            .unwrap_or_else(|e| {
                panic!(
                    "pre-492 migration {} ({}) failed: {e}",
                    m.version, m.description
                )
            });
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
             VALUES (?1, ?2, 1, ?3, 1)",
        )
        .bind(m.version)
        .bind(m.description.as_ref())
        .bind(m.checksum.as_ref())
        .execute(pool)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn legacy_db_converges_losslessly_with_backup_and_chatgpt_web_normalization() {
    let db_path = std::env::temp_dir().join(format!("aiw-492-mig-{}.db", uuid::Uuid::new_v4()));
    let bak_path = {
        let mut s = db_path.as_os_str().to_os_string();
        s.push(".bak");
        PathBuf::from(s)
    };
    let legacy_pool = connect_pool(&db_path).await.expect("connect legacy");
    apply_migrations_before_492(&legacy_pool).await;

    let polluted = LEGACY_POLLUTED_CHATGPT_WEB_SOURCE_ID;
    let now = "2026-12-20T10:00:00Z";

    // Seed adapters, streams, cursor, account, web_sync_account_configs, and tombstone.
    for (id, name) in [("codex", "Codex"), ("chatgpt-web", "ChatGPT Web")] {
        sqlx::query(
            "INSERT OR REPLACE INTO conversation_adapters \
             (id, name, kind, version, enabled, trust_state, capabilities, input_kinds, \
              card_kinds_json, created_at, updated_at) \
             VALUES (?1, ?2, 'external', '1.0.0', 1, 'trusted', '[]', '[]', '[]', ?3, ?3)",
        )
        .bind(id)
        .bind(name)
        .bind(now)
        .execute(&legacy_pool)
        .await
        .unwrap();
    }
    sqlx::query(
        "INSERT INTO conversation_streams (id, adapter_id, name, kind, location, created_at, updated_at) \
         VALUES ('codex-live', 'codex', 'Codex', 'live', '~/.codex', ?1, ?1), \
                (?2, 'chatgpt-web', 'ChatGPT Web', 'directory', '~/exports', ?1, ?1)",
    )
    .bind(now)
    .bind(polluted)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversation_sync_cursors (stream_key, adapter_id, last_synced_at, updated_at) \
         VALUES (?1, 'chatgpt-web', ?2, ?2)",
    )
    .bind(polluted)
    .bind(now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, domain, provider, auth_type, display_name, status, created_at, updated_at) \
         VALUES ('acc-web-1', 'web_sync', 'chatgpt-web', 'cookie', 'Web User', 'active', ?1, ?1)",
    )
    .bind(now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO web_sync_account_configs \
         (account_id, site_id, profile_stored_path, source_id, keep_alive_enabled, keep_alive_interval_hours) \
         VALUES ('acc-web-1', 'chatgpt-web', '~/profiles/cgpt', ?1, 0, 24)",
    )
    .bind(polluted)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversation_cleanup_tombstones (source_id, external_id, session_id, cleaned_at) \
         VALUES (?1, 'tomb-ext-1', 'web-record-session-deadbeef', ?2)",
    )
    .bind(polluted)
    .bind(now)
    .execute(&legacy_pool)
    .await
    .unwrap();

    // Seed parent + subagent conversation sessions with exact 64-hex legacy IDs and translations.
    let (p_head, p_tail) = derive_session_id_parts("codex-live", "parent-ext-1");
    let parent_sid = format_canonical_session_id(ConversationRecordKind::Session, &p_head, &p_tail);
    let (c_head, c_tail) = derive_session_id_parts("codex-live", "child-ext-1");
    let child_sid = format_canonical_session_id(ConversationRecordKind::Session, &c_head, &c_tail);
    let child_purpose = format!(r#"{{"parent_session_id":"{parent_sid}"}}"#);
    let parent_tid = derive_turn_id("conversation-turn", &parent_sid, 0);
    let child_tid = derive_turn_id("conversation-turn", &child_sid, 0);

    sqlx::query(
        "INSERT INTO conversation_sessions \
         (id, source_id, adapter_id, external_id, title, project_path, started_at, updated_at, \
          missing, created_at, imported_at, execution_origin, execution_purpose, user_visible) \
         VALUES (?1, 'codex-live', 'codex', 'parent-ext-1', 'Parent', '~/proj', ?3, ?3, 0, ?3, ?3, 'user', NULL, 1), \
                (?2, 'codex-live', 'codex', 'child-ext-1', 'Child', '~/proj', ?3, ?3, 0, ?3, ?3, 'subagent', ?4, 0)",
    )
    .bind(&parent_sid)
    .bind(&child_sid)
    .bind(now)
    .bind(&child_purpose)
    .execute(&legacy_pool)
    .await
    .unwrap();

    let process_json = r#"{"response_seq":2,"response_translated_text":"回答译文","items":[{"seq":0,"kind":"command","content":"cargo test","label":"Test","translated_text":"命令译文"}]}"#;
    sqlx::query(
        "INSERT INTO conversation_turns \
         (id, session_id, turn_index, prompt, process, response, started_at, imported_at, model) \
         VALUES (?1, ?2, 0, 'Run tests', ?3, 'All passed', ?4, ?4, 'gpt-5'), \
                (?5, ?6, 0, 'Subtask', NULL, 'Sub done', ?4, ?4, 'gpt-5')",
    )
    .bind(&parent_tid)
    .bind(&parent_sid)
    .bind(process_json)
    .bind(now)
    .bind(&child_tid)
    .bind(&child_sid)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO conversation_parts (turn_id, part_index, id_key, kind, content, attrs_json, translated_text) \
         VALUES (?1, 1, X'0000000000000001', 'tool', 'Retained detail', '{}', '零件译文')",
    )
    .bind(&parent_tid)
    .execute(&legacy_pool)
    .await
    .unwrap();

    // Seed polluted chatgpt-web record session + turn + part.
    let (w_old_h, w_old_t) = derive_session_id_parts(polluted, "cgpt-ext-1");
    let w_old_sid = format_canonical_session_id(ConversationRecordKind::Web, &w_old_h, &w_old_t);
    let w_old_tid = derive_turn_id("web-record-turn", &w_old_sid, 0);
    sqlx::query(
        "INSERT INTO web_record_sessions \
         (id, source_id, adapter_id, external_id, title, started_at, updated_at, missing, created_at, imported_at) \
         VALUES (?1, ?2, 'chatgpt-web', 'cgpt-ext-1', 'Web Chat', ?3, ?3, 0, ?3, ?3)",
    )
    .bind(&w_old_sid)
    .bind(polluted)
    .bind(now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO web_record_turns (id, session_id, turn_index, prompt, process, response, started_at, imported_at) \
         VALUES (?1, ?2, 0, 'Hi web', NULL, 'Web reply', ?3, ?3)",
    )
    .bind(&w_old_tid)
    .bind(&w_old_sid)
    .bind(now)
    .execute(&legacy_pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO web_record_parts (turn_id, part_index, id_key, kind, content, translated_text) \
         VALUES (?1, 0, X'0000000000000002', 'process', 'Web step', '网页译文')",
    )
    .bind(&w_old_tid)
    .execute(&legacy_pool)
    .await
    .unwrap();

    legacy_pool.close().await;

    // Trigger #492 upgrade via the composition-root hook: conversations converge
    // inside the transaction and the injected cross-slice hook rebinds rows it
    // owns (the real accounts hook lives in `backend/accounts`; this test pins
    // the kernel hook plumbing without depending on that slice).
    let hook = ConversationsMigrationHook::with_source_id_rebind(std::sync::Arc::new(
        TestWebSyncSourceRebindHook,
    ));
    let db =
        open_migrated_database_with_hooks(&db_path, DatabasePoolProfile::ResidentHost, &[&hook])
            .await
            .expect("migrate legacy db");
    let rpool = db.read_pool();

    // 1. Verified backup exists with SQLite magic header.
    assert!(bak_path.exists(), "expected .bak backup file");
    assert!(
        verify_sqlite_header(&bak_path),
        "backup must be valid SQLite"
    );

    // 2. Integrity, FK check, and auto_vacuum == INCREMENTAL (2).
    let fk_rows = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(rpool)
        .await
        .unwrap();
    assert!(fk_rows.is_empty(), "expected 0 FK violations");
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(rpool)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");
    let auto_vacuum: i64 = sqlx::query_scalar("PRAGMA auto_vacuum")
        .fetch_one(rpool)
        .await
        .unwrap();
    assert_eq!(auto_vacuum, 2);

    // 3. Legacy tables & retired indexes completely dropped.
    for gone_tbl in [
        "conversation_parts",
        "web_record_parts",
        "conversation_triad_part_keys",
        "_legacy_v1_conversation_sessions",
        "_legacy_v1_conversation_turns",
        "_legacy_v1_conversation_parts",
        "_legacy_v1_web_record_sessions",
        "_legacy_v1_web_record_turns",
        "_legacy_v1_web_record_parts",
    ] {
        assert!(
            !table_exists(rpool, gone_tbl).await.unwrap(),
            "{gone_tbl} should be dropped"
        );
    }
    let remaining_indexes: Vec<String> =
        sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'index'")
            .fetch_all(rpool)
            .await
            .unwrap();
    for gone_idx in [
        "idx_conversation_turns_session",
        "idx_conversation_turns_session_model",
        "idx_conversation_turns_usage",
        "idx_web_record_turns_session",
        "idx_web_record_turns_session_model",
        "idx_conversation_parts_id_key",
        "idx_conversation_parts_turn_id",
        "idx_web_record_parts_id_key",
        "idx_web_record_parts_turn_id",
    ] {
        assert!(
            !remaining_indexes.iter().any(|n| n == gone_idx),
            "retired index {gone_idx} must be dropped"
        );
    }

    // 4. Lossless 64-hex ID round-trip + parent_session_id FK linking + translations in sidecar.
    let (psid_b, _) = parse_canonical_session_id_parts(&parent_sid).unwrap();
    let (csid_b, _) = parse_canonical_session_id_parts(&child_sid).unwrap();
    let stored_parent_fk: Vec<u8> = sqlx::query_scalar(
        "SELECT parent_session_id FROM conversation_sessions WHERE session_id = ?1",
    )
    .bind(csid_b.as_slice())
    .fetch_one(rpool)
    .await
    .unwrap();
    assert_eq!(stored_parent_fk.as_slice(), psid_b.as_slice());

    let trans_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_translations WHERE session_id = ?1")
            .bind(psid_b.as_slice())
            .fetch_one(rpool)
            .await
            .unwrap();
    assert_eq!(
        trans_count, 3,
        "command, retained part, and response translations must migrate"
    );

    let hydrated = load_session_turns_hydrated_sqlx(
        rpool,
        ConversationRecordKind::Session,
        &psid_b,
        &parent_sid,
    )
    .await
    .unwrap();
    assert_eq!(hydrated[0].turn.id, parent_tid);
    assert!(hydrated[0]
        .parts
        .iter()
        .any(|p| p.translated_text.as_deref() == Some("命令译文")));
    assert!(hydrated[0]
        .parts
        .iter()
        .any(|p| p.translated_text.as_deref() == Some("零件译文")));
    assert!(hydrated[0]
        .parts
        .iter()
        .any(|p| p.translated_text.as_deref() == Some("回答译文")));

    // 5. All polluted chatgpt-web rows normalized to `chatgpt-web-export` across all 5 tables.
    let checks: &[(&str, &str)] = &[
        (
            "SELECT COUNT(*) FROM web_record_sessions WHERE source_id LIKE '%util6%'",
            "web_record_sessions",
        ),
        (
            "SELECT COUNT(*) FROM conversation_streams WHERE id LIKE '%util6%'",
            "conversation_streams",
        ),
        (
            "SELECT COUNT(*) FROM conversation_sync_cursors WHERE stream_key LIKE '%util6%'",
            "conversation_sync_cursors",
        ),
        (
            "SELECT COUNT(*) FROM web_sync_account_configs WHERE source_id LIKE '%util6%'",
            "web_sync_account_configs",
        ),
        (
            "SELECT COUNT(*) FROM conversation_cleanup_tombstones WHERE source_id LIKE '%util6%'",
            "conversation_cleanup_tombstones",
        ),
    ];
    for (sql, label) in checks {
        let cnt: i64 = sqlx::query_scalar(AssertSqlSafe((*sql).to_string()))
            .fetch_one(rpool)
            .await
            .unwrap();
        assert_eq!(cnt, 0, "{label} must contain 0 polluted util6 rows");
    }
    let clean_web_src: String =
        sqlx::query_scalar("SELECT source_id FROM web_record_sessions LIMIT 1")
            .fetch_one(rpool)
            .await
            .unwrap();
    assert_eq!(clean_web_src, CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID);

    let (w_new_h, w_new_t) =
        derive_session_id_parts(CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID, "cgpt-ext-1");
    let w_new_sid = format_canonical_session_id(ConversationRecordKind::Web, &w_new_h, &w_new_t);
    let w_new_tid = derive_turn_id("web-record-turn", &w_new_sid, 0);
    let _ = derive_part_id("web-record-part", &w_new_tid, 0);
    let w_trans_cnt: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM web_record_translations WHERE session_id = ?1")
            .bind(w_new_h.as_slice())
            .fetch_one(rpool)
            .await
            .unwrap();
    assert_eq!(w_trans_cnt, 1);

    let revisions = asset_core::db::load_state_revisions_sqlx(rpool)
        .await
        .unwrap();
    assert_eq!(
        revisions.revision(asset_core::contracts::StateDomain::Accounts),
        1,
        "hook returning Some(Accounts) must bump accounts exactly once inside the convergence tx"
    );
    assert_eq!(
        revisions.revision(asset_core::contracts::StateDomain::Conversations),
        1,
        "convergence tx must bump conversations exactly once"
    );

    let _ = fs::remove_file(&db_path);
    let _ = fs::remove_file(&bak_path);
}
