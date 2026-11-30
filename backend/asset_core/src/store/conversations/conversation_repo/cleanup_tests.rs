use super::*;
use crate::backend::domain::conversations::{
    conversation_id_fragment, derive_conversation_turn_id,
};
use crate::backend::domain::stable_id;
use crate::backend::domain::{
    ConversationSource, ConversationSourceKind, ConversationSyncMode,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use crate::backend::store::Database;
use std::path::PathBuf;
use uuid::Uuid;

const TENANT: &str = "cleanup-tenant";

struct TestDb {
    database: Database,
    path: PathBuf,
}

impl TestDb {
    async fn open() -> Self {
        let path =
            std::env::temp_dir().join(format!("assetiweave-cleanup-{}.sqlite", Uuid::new_v4()));
        let database = Database::open_async(&path).await.expect("open database");
        sqlx::query(
            r#"
            INSERT OR IGNORE INTO tenants (id, slug, name, kind, status, created_at, updated_at)
            VALUES (?1, ?1, ?1, 'local_workspace', 'active', ?2, ?2)
            "#,
        )
        .bind(TENANT)
        .bind("2026-11-30T00:00:00Z")
        .execute(database.pool())
        .await
        .expect("seed tenant");
        Self { database, path }
    }

    fn pool(&self) -> &SqlitePool {
        self.database.pool()
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(self.path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(self.path.with_extension("sqlite-shm"));
    }
}

fn tombstone(external_id: &str) -> ConversationCleanupTombstone {
    ConversationCleanupTombstone {
        session_id: format!("conversation-session-{external_id}"),
        source_id: "source-a".to_string(),
        external_id: external_id.to_string(),
        category: Some("low_value_noise".to_string()),
        reason: Some("manual clean".to_string()),
        cleaned_at: "2026-11-30T00:00:00Z".to_string(),
    }
}

fn test_source(id: &str) -> ConversationSource {
    ConversationSource {
        id: id.to_string(),
        adapter_id: "codex".to_string(),
        name: format!("{id} source"),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/cleanup-sessions".to_string(),
        config_json: None,
        enabled: true,
        last_synced_at: None,
        last_sync_status: None,
        created_at: "2026-11-30T00:00:00Z".to_string(),
        updated_at: "2026-11-30T00:00:00Z".to_string(),
    }
}

async fn seed_source(db: &TestDb, source: &ConversationSource) {
    sqlx::query(
        r#"
        INSERT OR REPLACE INTO conversation_sources (
            tenant_id, id, adapter_id, name, kind, location, config_json, enabled,
            created_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, 1, ?7, ?7)
        "#,
    )
    .bind(TENANT)
    .bind(&source.id)
    .bind(&source.adapter_id)
    .bind(&source.name)
    .bind("directory")
    .bind(&source.location)
    .bind(&source.created_at)
    .execute(db.pool())
    .await
    .expect("seed source");
}

fn normalized_session(external_id: &str) -> NormalizedConversationSession {
    NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some(format!("session {external_id}")),
        project_path: Some("/tmp/project".to_string()),
        turns: vec![NormalizedConversationTurn {
            turn_index: 0,
            prompt: format!("prompt {external_id}"),
            parts: Vec::new(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

async fn seed_tombstone(db: &TestDb, external_id: &str) {
    let mut tx = db.pool().begin().await.unwrap();
    upsert_conversation_cleanup_tombstone_sqlx_tx(&mut tx, TENANT, &tombstone(external_id))
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

async fn session_external_ids(db: &TestDb) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT external_id FROM conversation_sessions WHERE tenant_id = ?1 ORDER BY external_id",
    )
    .bind(TENANT)
    .fetch_all(db.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn tombstone_round_trips_and_scopes_by_source_and_tenant() {
    let db = TestDb::open().await;
    let mut tx = db.pool().begin().await.unwrap();
    upsert_conversation_cleanup_tombstone_sqlx_tx(&mut tx, TENANT, &tombstone("t3code:t1"))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    assert!(
        conversation_cleanup_tombstone_exists_sqlx(db.pool(), TENANT, "source-a", "t3code:t1")
            .await
            .unwrap()
    );
    assert!(
        !conversation_cleanup_tombstone_exists_sqlx(db.pool(), TENANT, "source-b", "t3code:t1")
            .await
            .unwrap(),
        "tombstones must be scoped by source"
    );
    assert!(
        !conversation_cleanup_tombstone_exists_sqlx(
            db.pool(),
            "other-tenant",
            "source-a",
            "t3code:t1"
        )
        .await
        .unwrap(),
        "tombstones must be scoped by tenant"
    );
    assert!(!conversation_cleanup_tombstone_exists_sqlx(
        db.pool(),
        TENANT,
        "source-a",
        "t3code:t2"
    )
    .await
    .unwrap());
}

#[tokio::test]
async fn tombstone_upsert_refreshes_category_and_cleaned_at() {
    let db = TestDb::open().await;
    let mut tx = db.pool().begin().await.unwrap();
    upsert_conversation_cleanup_tombstone_sqlx_tx(&mut tx, TENANT, &tombstone("t3code:t1"))
        .await
        .unwrap();
    let mut updated = tombstone("t3code:t1");
    updated.category = Some("missing_migrated".to_string());
    updated.cleaned_at = "2026-12-01T00:00:00Z".to_string();
    upsert_conversation_cleanup_tombstone_sqlx_tx(&mut tx, TENANT, &updated)
        .await
        .unwrap();
    tx.commit().await.unwrap();

    let row: (String, Option<String>, String) = sqlx::query_as(
        "SELECT session_id, category, cleaned_at FROM conversation_cleanup_tombstones WHERE tenant_id = ?1",
    )
    .bind(TENANT)
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(row.1.as_deref(), Some("missing_migrated"));
    assert_eq!(row.2, "2026-12-01T00:00:00Z");
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_cleanup_tombstones WHERE tenant_id = ?1",
    )
    .bind(TENANT)
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(count, 1, "identity is unique per tenant/source/external id");
}

#[tokio::test]
async fn basic_import_skips_tombstoned_sessions_and_keeps_others_intact() {
    let db = TestDb::open().await;
    let source = test_source("source-a");
    seed_source(&db, &source).await;
    seed_tombstone(&db, "noise").await;

    let sessions = vec![normalized_session("noise"), normalized_session("keep")];
    let result = import_conversation_sessions_sqlx(db.pool(), TENANT, &source, &sessions, false)
        .await
        .unwrap();

    assert_eq!(session_external_ids(&db).await, vec!["keep".to_string()]);
    assert_eq!(result.skipped_session_count, 1);
    assert_eq!(result.changed_session_count, 1);
}

#[tokio::test]
async fn tombstone_does_not_block_other_sources_with_same_external_id() {
    let db = TestDb::open().await;
    let source_a = test_source("source-a");
    let source_b = test_source("source-b");
    seed_source(&db, &source_a).await;
    seed_source(&db, &source_b).await;
    seed_tombstone(&db, "shared").await;

    import_conversation_sessions_sqlx(
        db.pool(),
        TENANT,
        &source_a,
        &[normalized_session("shared")],
        false,
    )
    .await
    .unwrap();
    import_conversation_sessions_sqlx(
        db.pool(),
        TENANT,
        &source_b,
        &[normalized_session("shared")],
        false,
    )
    .await
    .unwrap();

    let rows: Vec<String> = sqlx::query_scalar(
        "SELECT source_id FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'shared'",
    )
    .bind(TENANT)
    .fetch_all(db.pool())
    .await
    .unwrap();
    assert_eq!(rows, vec!["source-b".to_string()]);
}

#[tokio::test]
async fn full_sync_advanced_import_skips_tombstoned_sessions_and_does_not_resurrect() {
    let db = TestDb::open().await;
    let source = test_source("source-a");
    seed_source(&db, &source).await;

    let sessions = vec![normalized_session("noise"), normalized_session("keep")];
    let discovered = ["noise", "keep"]
        .iter()
        .map(|id| id.to_string())
        .collect::<BTreeSet<_>>();
    // 先正常导入，模拟"清理前"的库状态。
    import_conversation_sessions_advanced_sqlx(
        db.pool(),
        TENANT,
        &source,
        &sessions,
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        0,
        None,
        ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .unwrap();
    assert_eq!(
        session_external_ids(&db).await,
        vec!["keep".to_string(), "noise".to_string()]
    );

    // 人工清理 noise 后，下一轮全量同步不得把它复活。
    seed_tombstone(&db, "noise").await;
    sqlx::query("DELETE FROM conversation_sessions WHERE tenant_id = ?1 AND external_id = 'noise'")
        .bind(TENANT)
        .execute(db.pool())
        .await
        .unwrap();
    let result = import_conversation_sessions_advanced_sqlx(
        db.pool(),
        TENANT,
        &source,
        &sessions,
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        0,
        None,
        ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .unwrap();

    assert_eq!(session_external_ids(&db).await, vec!["keep".to_string()]);
    assert!(result.skipped_session_count >= 1);
}

struct SessionSeed {
    external_id: &'static str,
    source_id: &'static str,
    missing: bool,
    execution_origin: &'static str,
    user_visible: bool,
    execution_purpose: Option<String>,
}

impl SessionSeed {
    fn normal(external_id: &'static str) -> Self {
        Self {
            external_id,
            source_id: "source-a",
            missing: false,
            execution_origin: "user",
            user_visible: true,
            execution_purpose: None,
        }
    }
}

async fn insert_session(db: &TestDb, seed: &SessionSeed) -> String {
    let session_id = stable_id("conversation-session", &[seed.source_id, seed.external_id]);
    sqlx::query(
        r#"
        INSERT INTO conversation_sessions (
            tenant_id, id, source_id, adapter_id, external_id, title, project_path,
            missing, created_at, imported_at, execution_origin, execution_purpose, user_visible
        ) VALUES (?1, ?2, ?3, 'codex', ?4, ?5, '/tmp/project', ?6, ?7, ?7, ?8, ?9, ?10)
        "#,
    )
    .bind(TENANT)
    .bind(&session_id)
    .bind(seed.source_id)
    .bind(seed.external_id)
    .bind(format!("title {}", seed.external_id))
    .bind(if seed.missing { 1_i64 } else { 0_i64 })
    .bind("2026-11-30T00:00:00Z")
    .bind(seed.execution_origin)
    .bind(seed.execution_purpose.as_deref())
    .bind(if seed.user_visible { 1_i64 } else { 0_i64 })
    .execute(db.pool())
    .await
    .expect("insert session");

    let turn_id = derive_conversation_turn_id(&session_id, 0);
    sqlx::query(
        r#"
        INSERT INTO conversation_turns (
            tenant_id, id, session_id, turn_index, prompt, started_at, imported_at
        ) VALUES (?1, ?2, ?3, 0, 'hello', '2026-11-30T00:00:00Z', '2026-11-30T00:00:00Z')
        "#,
    )
    .bind(TENANT)
    .bind(&turn_id)
    .bind(&session_id)
    .execute(db.pool())
    .await
    .expect("insert turn");
    sqlx::query(
        r#"
        INSERT INTO conversation_parts (tenant_id, turn_id, part_index, id_key, kind, content)
        VALUES (?1, ?2, 0, X'00', 'text', 'world')
        "#,
    )
    .bind(TENANT)
    .bind(&turn_id)
    .execute(db.pool())
    .await
    .expect("insert part");
    session_id
}

#[tokio::test]
async fn candidate_query_returns_normal_and_missing_sessions_with_derived_metrics() {
    let db = TestDb::open().await;
    let normal_id = insert_session(&db, &SessionSeed::normal("normal")).await;
    let missing_id = insert_session(
        &db,
        &SessionSeed {
            missing: true,
            ..SessionSeed::normal("zombie")
        },
    )
    .await;
    insert_session(
        &db,
        &SessionSeed {
            execution_origin: "subagent",
            user_visible: false,
            execution_purpose: Some("{\"parent_session_id\":\"parent\"}".to_string()),
            ..SessionSeed::normal("hidden-child")
        },
    )
    .await;
    insert_session(
        &db,
        &SessionSeed {
            source_id: "source-b",
            ..SessionSeed::normal("other-source")
        },
    )
    .await;

    let rows = list_conversation_cleanup_candidates_sqlx(
        db.pool(),
        TENANT,
        ConversationCleanupCandidateFilter {
            include_missing: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let mut externals: Vec<&str> = rows.iter().map(|row| row.external_id.as_str()).collect();
    externals.sort_unstable();
    assert_eq!(externals, vec!["normal", "other-source", "zombie"]);

    let normal = rows.iter().find(|row| row.external_id == "normal").unwrap();
    assert_eq!(normal.session_id, normal_id);
    assert_eq!(normal.short_id, conversation_id_fragment(&normal_id));
    assert_eq!(normal.short_id.len(), 8);
    assert_eq!(normal.title, "title normal");
    assert_eq!(normal.source_id, "source-a");
    assert_eq!(normal.adapter_id, "codex");
    assert!(!normal.missing);
    assert_eq!(normal.execution_origin, "user");
    assert_eq!(normal.first_prompt.as_deref(), Some("hello"));
    assert_eq!(normal.turn_count, 1);
    assert_eq!(normal.estimated_bytes, 10, "prompt(5) + part content(5)");

    let zombie = rows.iter().find(|row| row.external_id == "zombie").unwrap();
    assert_eq!(zombie.session_id, missing_id);
    assert!(zombie.missing);
}

#[tokio::test]
async fn candidate_query_honours_source_and_missing_filters_without_touching_list_semantics() {
    let db = TestDb::open().await;
    insert_session(&db, &SessionSeed::normal("normal")).await;
    insert_session(
        &db,
        &SessionSeed {
            missing: true,
            ..SessionSeed::normal("zombie")
        },
    )
    .await;
    insert_session(
        &db,
        &SessionSeed {
            source_id: "source-b",
            missing: true,
            ..SessionSeed::normal("other-zombie")
        },
    )
    .await;

    let visible_only = list_conversation_cleanup_candidates_sqlx(
        db.pool(),
        TENANT,
        ConversationCleanupCandidateFilter::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        visible_only
            .iter()
            .map(|row| row.external_id.as_str())
            .collect::<Vec<_>>(),
        vec!["normal"]
    );

    let source_scoped = list_conversation_cleanup_candidates_sqlx(
        db.pool(),
        TENANT,
        ConversationCleanupCandidateFilter {
            source_id: Some("source-a"),
            include_missing: true,
            include_hidden: false,
        },
    )
    .await
    .unwrap();
    let mut source_scoped_externals = source_scoped
        .iter()
        .map(|row| row.external_id.as_str())
        .collect::<Vec<_>>();
    source_scoped_externals.sort_unstable();
    assert_eq!(source_scoped_externals, vec!["normal", "zombie"]);

    let listed = list_conversation_sessions_sqlx(db.pool(), TENANT, None, None, None, 50, 0)
        .await
        .unwrap();
    assert!(
        listed.iter().all(|item| !item.session.missing),
        "existing list must keep hiding missing sessions"
    );
}

async fn insert_session_tree(
    db: &TestDb,
    seed: &SessionSeed,
    turns: i64,
    parts_per_turn: i64,
) -> String {
    let session_id = insert_session(db, seed).await;
    // insert_session 已写入 1 轮 1 零件；这里补齐剩余轮次与零件。
    let first_turn_id = derive_conversation_turn_id(&session_id, 0);
    for part_index in 1..parts_per_turn {
        sqlx::query(
            r#"
            INSERT INTO conversation_parts (tenant_id, turn_id, part_index, id_key, kind, content)
            VALUES (?1, ?2, ?3, X'00', 'text', 'world')
            "#,
        )
        .bind(TENANT)
        .bind(&first_turn_id)
        .bind(part_index)
        .execute(db.pool())
        .await
        .expect("insert part");
    }
    for turn_index in 1..turns {
        let turn_id = derive_conversation_turn_id(&session_id, turn_index);
        sqlx::query(
            r#"
            INSERT INTO conversation_turns (
                tenant_id, id, session_id, turn_index, prompt, started_at, imported_at
            ) VALUES (?1, ?2, ?3, ?4, 'hello', '2026-11-30T00:00:00Z', '2026-11-30T00:00:00Z')
            "#,
        )
        .bind(TENANT)
        .bind(&turn_id)
        .bind(&session_id)
        .bind(turn_index)
        .execute(db.pool())
        .await
        .expect("insert turn");
        for part_index in 0..parts_per_turn {
            sqlx::query(
                r#"
                INSERT INTO conversation_parts (tenant_id, turn_id, part_index, id_key, kind, content)
                VALUES (?1, ?2, ?3, X'00', 'text', 'world')
                "#,
            )
            .bind(TENANT)
            .bind(&turn_id)
            .bind(part_index)
            .execute(db.pool())
            .await
            .expect("insert part");
        }
    }
    session_id
}

async fn seed_search_health(db: &TestDb, health: &str) -> i64 {
    sqlx::query(
        r#"
        INSERT INTO conversation_search_index_state (
            tenant_id, index_instance_id, schema_version, tokenizer_version,
            corpus_policy_version, source_revision, health, updated_at
        ) VALUES (?1, 'test-index', 1, 1, 1, 3, ?2, '2026-11-30T00:00:00Z')
        ON CONFLICT(tenant_id) DO UPDATE SET health = excluded.health, source_revision = 3
        "#,
    )
    .bind(TENANT)
    .bind(health)
    .execute(db.pool())
    .await
    .expect("seed search index state");
    3
}

async fn count_rows(db: &TestDb, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM {table} WHERE tenant_id = ?1"
    )))
    .bind(TENANT)
    .fetch_one(db.pool())
    .await
    .unwrap()
}

/// 检索索引状态快照：`(source_revision, health)`。
///
/// 用于验证回滚后检索修订号与索引健康度都回到删除前的值，而不是用硬编码常量。
async fn search_state_snapshot(db: &TestDb) -> (i64, String) {
    sqlx::query_as(
        "SELECT source_revision, health FROM conversation_search_index_state WHERE tenant_id = ?1",
    )
    .bind(TENANT)
    .fetch_one(db.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn cascade_delete_removes_descendants_and_parts_and_bumps_search_revision() {
    let db = TestDb::open().await;
    let parent_id = insert_session_tree(&db, &SessionSeed::normal("parent"), 2, 2).await;
    let child_purpose = format!("{{\"parent_session_id\":\"{parent_id}\"}}");
    let child_id = insert_session_tree(
        &db,
        &SessionSeed {
            execution_origin: "subagent",
            user_visible: false,
            execution_purpose: Some(child_purpose),
            ..SessionSeed::normal("child")
        },
        1,
        2,
    )
    .await;
    let grandchild_purpose = format!("{{\"parent_session_id\":\"{child_id}\"}}");
    insert_session_tree(
        &db,
        &SessionSeed {
            execution_origin: "subagent",
            user_visible: false,
            execution_purpose: Some(grandchild_purpose),
            ..SessionSeed::normal("grandchild")
        },
        1,
        1,
    )
    .await;
    insert_session_tree(&db, &SessionSeed::normal("unrelated"), 1, 1).await;
    seed_search_health(&db, "ready").await;

    let result = delete_conversation_sessions_cascade_sqlx(
        db.pool(),
        TENANT,
        std::slice::from_ref(&parent_id),
        Some("low_value_noise"),
        Some("manual"),
    )
    .await
    .unwrap();

    assert_eq!(result.deleted.sessions, 3);
    assert_eq!(result.deleted.subagent_sessions, 2);
    assert_eq!(result.deleted.turns, 4);
    assert_eq!(result.deleted.parts, 7);
    assert!(result.not_found_session_ids.is_empty());
    assert_eq!(result.tombstoned.len(), 1);
    assert_eq!(result.tombstoned[0].external_id, "parent");
    assert_eq!(
        result.tombstoned[0].category.as_deref(),
        Some("low_value_noise")
    );
    assert_eq!(result.search_source_revision, 4);
    assert_eq!(result.search_index_health.as_deref(), Some("stale"));

    assert_eq!(
        session_external_ids(&db).await,
        vec!["unrelated".to_string()]
    );
    assert_eq!(count_rows(&db, "conversation_turns").await, 1);
    assert_eq!(count_rows(&db, "conversation_parts").await, 1);
    assert!(
        conversation_cleanup_tombstone_exists_sqlx(db.pool(), TENANT, "source-a", "parent")
            .await
            .unwrap()
    );

    let audit = crate::backend::application::conversations::conversation_maintenance_ops::audit_conversation_data_sqlx(
        db.pool(),
        TENANT,
        Some("session"),
        None,
        false,
        None,
        &mut |_, _, _| {},
    )
    .await
    .expect("audit conversation data");
    let orphan_issues = audit["issues"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|issue| {
            issue["category"]
                .as_str()
                .is_some_and(|category| matches!(category, "orphan_turns" | "orphan_parts"))
        })
        .filter(|issue| issue["affected_count"].as_i64().unwrap_or(0) > 0)
        .collect::<Vec<_>>();
    assert!(
        orphan_issues.is_empty(),
        "级联删除后不得残留孤儿轮次或孤儿零件: {orphan_issues:?}"
    );
}

#[tokio::test]
async fn cascade_delete_reports_unknown_ids_and_only_tombstones_deleted_roots() {
    let db = TestDb::open().await;
    let parent_id = insert_session_tree(&db, &SessionSeed::normal("parent"), 1, 1).await;

    let result = delete_conversation_sessions_cascade_sqlx(
        db.pool(),
        TENANT,
        &[parent_id, "conversation-session-does-not-exist".to_string()],
        None,
        None,
    )
    .await
    .unwrap();

    assert_eq!(
        result.not_found_session_ids,
        vec!["conversation-session-does-not-exist".to_string()]
    );
    assert_eq!(result.deleted.sessions, 1);
    assert_eq!(result.tombstoned.len(), 1);
    assert_eq!(result.tombstoned[0].category, None);
    assert!(!conversation_cleanup_tombstone_exists_sqlx(
        db.pool(),
        TENANT,
        "source-a",
        "conversation-session-does-not-exist"
    )
    .await
    .unwrap());
}

#[tokio::test]
async fn cascade_delete_tx_rolls_back_facts_and_tombstone_together() {
    let db = TestDb::open().await;
    let parent_id = insert_session_tree(&db, &SessionSeed::normal("parent"), 1, 1).await;
    seed_search_health(&db, "ready").await;
    let search_before = search_state_snapshot(&db).await;

    {
        let mut tx = db.pool().begin().await.unwrap();
        let result = delete_conversation_sessions_cascade_sqlx_tx(
            &mut tx,
            TENANT,
            std::slice::from_ref(&parent_id),
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.deleted.sessions, 1);
        // 不提交，模拟删除阶段失败回滚。
        drop(tx);
    }

    assert_eq!(session_external_ids(&db).await, vec!["parent".to_string()]);
    assert_eq!(count_rows(&db, "conversation_turns").await, 1);
    assert_eq!(count_rows(&db, "conversation_parts").await, 1);
    assert!(
        !conversation_cleanup_tombstone_exists_sqlx(db.pool(), TENANT, "source-a", "parent")
            .await
            .unwrap(),
        "tombstone must never outlive a rolled back deletion"
    );
    // 检索修订号与索引健康度也必须随事务一起回滚到删除前快照（用快照比较，不硬编码）。
    assert_eq!(
        search_state_snapshot(&db).await,
        search_before,
        "search revision and index health must roll back with the deletion transaction"
    );
}
