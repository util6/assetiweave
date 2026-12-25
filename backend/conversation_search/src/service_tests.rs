use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_core::contracts::execution::unconfigured_execution_port;
use asset_core::contracts::ports::{MemoryReferencePort, SourceRootLookupPort};
use asset_core::contracts::{AppErrorView, StateDomain};
use asset_core::db::{
    load_state_revisions_sqlx, open_migrated_database_with_hooks, Database, DatabasePoolProfile,
};
use asset_core::events::DomainEventConsumer;
use asset_core::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::tasks::{StageStatus, TaskRuntime, TaskState};
use chrono::{Duration, Utc};
use conversations::test_support::{
    import_conversation_sessions_sqlx, seed_three_tier_session_sqlx, seed_three_tier_turn_sqlx,
    upsert_conversation_stream_sqlx, SeedSessionRow, SeedTurnRow,
};
use conversations::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationDatabaseMergeParams, ConversationDatabaseMergeReport, ConversationPartKind,
    ConversationPartRole, ConversationPartTranslationUpdateParams, ConversationRecordKind,
    ConversationSearchCardType, ConversationSearchIndexHealth, ConversationSearchIndexState,
    ConversationSearchParams, ConversationSessionListParams, ConversationSourceKind,
    ConversationStream, ConversationTurnGetParams, ConversationsMigrationHook,
    ConversationsRuntime, ConversationsService, NormalizedConversationPart,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::*;
use crate::event_handlers::SearchIndexAdvanceConsumer;

struct NoopMemoryReferences;

#[async_trait::async_trait]
impl MemoryReferencePort for NoopMemoryReferences {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        Ok(HashSet::new())
    }
}

struct NoopSourceRoots;

#[async_trait::async_trait]
impl SourceRootLookupPort for NoopSourceRoots {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView> {
        Ok(Vec::new())
    }
}

struct TestApp {
    kernel: Arc<KernelRuntime>,
    db: Database,
    db_path: PathBuf,
    search: ConversationSearchService,
    conversations: ConversationsService,
}

impl TestApp {
    async fn open(db_path: PathBuf) -> Self {
        if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).expect("create db parent dir");
        }
        let hook = ConversationsMigrationHook::default();
        let db = open_migrated_database_with_hooks(
            &db_path,
            DatabasePoolProfile::ResidentHost,
            &[&hook],
        )
        .await
        .expect("open migrated database");
        Self::from_db(db_path, db).await
    }

    async fn from_db(db_path: PathBuf, db: Database) -> Self {
        let config = Arc::new(RuntimeConfig::for_isolated_db(db_path.clone()));
        let initial_settings =
            asset_core::runtime::settings_persistence::load_or_import_app_settings_sqlx(db.pool())
                .await
                .unwrap_or_else(|_| serde_json::json!({}));
        let kernel = KernelRuntime::new(
            db_path.clone(),
            db.clone(),
            unconfigured_execution_port(),
            TaskRuntime::with_runtime_handle(tokio::runtime::Handle::current()),
            config,
            initial_settings,
        );
        let search = ConversationSearchService::new(Arc::clone(&kernel));
        let conversations = ConversationsService::new(
            Arc::clone(&kernel),
            ConversationsRuntime::new(Vec::new()),
            Arc::new(NoopMemoryReferences),
            Arc::new(NoopSourceRoots),
            Arc::new(search.clone()),
            Arc::new(asset_core::contracts::NoopTrackedSkillCatalogPort),
        );
        Self {
            kernel,
            db,
            db_path,
            search,
            conversations,
        }
    }

    fn pool(&self) -> &SqlitePool {
        self.db.pool()
    }
}

fn temporary_database_path() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("assetiweave-test-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("test.sqlite")
}

fn age_directory(path: &Path, age: Duration) {
    let modified = std::time::SystemTime::now()
        .checked_sub(age.to_std().expect("duration fits"))
        .expect("subtract age from now");
    std::fs::File::open(path)
        .expect("open directory handle")
        .set_modified(modified)
        .expect("set directory mtime");
}

async fn upsert_export_fixture(app: &TestApp, root: &Path) -> String {
    let adapter_id = format!("fixture-export-{}", Uuid::new_v4());
    let source_id = format!("{adapter_id}-source");
    let manifest_path = root.join(format!("{adapter_id}.json"));
    let manifest_bytes = b"{}";
    std::fs::write(&manifest_path, manifest_bytes).expect("write placeholder manifest");
    let hash = format!("{:x}", Sha256::digest(manifest_bytes));
    let now = "2026-01-01T00:00:00Z".to_string();
    let adapter = ConversationAdapter {
        id: adapter_id.clone(),
        name: "Fixture export adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: None,
        content_hash: Some(hash.clone()),
        trusted_hash: Some(hash),
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: Vec::new(),
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let source = ConversationStream {
        id: source_id.clone(),
        adapter_id,
        name: "Fixture export source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let session = NormalizedConversationSession {
        external_id: "export-session".to_string(),
        title: Some("Export Fixture".to_string()),
        project_path: Some(root.join("project").to_string_lossy().to_string()),
        started_at: None,
        updated_at: None,
        source_locator: None,
        source_fingerprint: None,
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-1".to_string()),
            turn_index: 0,
            prompt: "Export this".to_string(),
            title: None,
            started_at: None,
            ended_at: None,
            model: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("Rust fallback should not appear".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: Some(
                    r#"{"content_card":{"type":"answer","format":"markdown"}}"#.to_string(),
                ),
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    conversations::upsert_conversation_adapter_sqlx(app.pool(), &adapter)
        .await
        .expect("upsert adapter");
    app.conversations
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .expect("declare fixture adapter enabled");
    upsert_conversation_stream_sqlx(app.pool(), &source)
        .await
        .expect("upsert source");
    import_conversation_sessions_sqlx(app.pool(), &source, &[session], false)
        .await
        .expect("import conversation sessions");
    let listed = app
        .conversations
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: Some(source.adapter_id),
            source_id: Some(source.id),
            limit: Some(1),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list fixture sessions");
    listed[0].session.id.clone()
}

async fn seed_searchable_db(path: &Path, ext_id: &str, keyword: &str) {
    let hook = ConversationsMigrationHook::default();
    let db = open_migrated_database_with_hooks(path, DatabasePoolProfile::ResidentHost, &[&hook])
        .await
        .expect("open seed db");
    let wp = db.write_pool().unwrap();
    let (cid, sid) = seed_three_tier_session_sqlx(
        wp,
        &SeedSessionRow {
            kind: ConversationRecordKind::Session,
            source_id: "merge-app-src",
            adapter_id: "codex",
            external_id: ext_id,
            title: &format!("Session {keyword}"),
            updated_at: Some("2026-12-20T00:00:00Z"),
            imported_at: "2026-12-20T00:00:00Z",
            ..Default::default()
        },
    )
    .await
    .unwrap();
    seed_three_tier_turn_sqlx(
        wp,
        &SeedTurnRow {
            kind: ConversationRecordKind::Session,
            session_id: sid,
            canonical_session_id: &cid,
            turn_index: 0,
            prompt: &format!("Discuss unique token {keyword} architecture"),
            response: Some(&format!("Detailed answer mentioning {keyword}")),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    db.read_pool().close().await;
    db.write_pool().unwrap().close().await;
}

fn contract_search_params(query: &str) -> ConversationSearchParams {
    ConversationSearchParams {
        record_kind: Some("session".to_string()),
        adapter_id: None,
        source_id: None,
        project_path: None,
        query: query.to_string(),
        content_types: Vec::new(),
        card_kinds: Vec::new(),
        semantic_roles: Vec::new(),
        include_prompts: None,
        include_cards: None,
        include_answers: None,
        since: None,
        until: None,
        timeline: false,
        limit: Some(20),
        offset: Some(0),
        search_options: None,
    }
}

#[test]
fn status_projection_exposes_dual_metric_fields() {
    let status = status_from_state(ConversationSearchIndexState {
        index_instance_id: "instance".to_string(),
        schema_version: 5,
        tokenizer_version: "tantivy-jieba-0.20.0".to_string(),
        corpus_policy_version: 1,
        source_revision: 3,
        indexed_revision: Some(3),
        active_generation: Some("generation-active".to_string()),
        health: ConversationSearchIndexHealth::Ready,
        document_count: 40,
        size_bytes: 124,
        active_size_bytes: 124,
        total_disk_bytes: 674,
        orphan_generation_count: 2,
        last_built_at: Some("2026-11-21T00:00:00Z".to_string()),
        last_error: None,
        lease_owner: None,
        lease_expires_at: None,
        updated_at: "2026-11-21T00:00:00Z".to_string(),
    });

    assert_eq!(status.active_size_bytes, 124);
    assert_eq!(status.total_disk_bytes, 674);
    assert_eq!(status.orphan_generation_count, 2);
    assert_eq!(status.size_bytes, status.active_size_bytes);
}

#[tokio::test]
async fn rebuild_fails_when_lease_is_held_by_another_writer() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let now = Utc::now();
    let lease_expires_at = now + Duration::minutes(10);
    let acquired = conversations::try_acquire_conversation_search_writer_lease_sqlx(
        database.pool(),
        "existing-worker",
        &now.to_rfc3339(),
        &lease_expires_at.to_rfc3339(),
    )
    .await
    .expect("acquire lease");
    assert!(acquired);

    let err = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect_err("should fail when lease is held");

    match err {
        AppError::Conflict(message) => {
            assert!(message.contains("already being rebuilt"));
        }
        other => panic!("expected AppError::Conflict, got {other:?}"),
    }

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[tokio::test]
async fn rebuild_and_search_lifecycle_and_version_upgrade() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let initial_status =
        conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("load initial state");
    assert_eq!(initial_status.source_revision, 0);

    let report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index");

    assert!(!report.generation.is_empty());
    assert_eq!(report.indexed_revision, 0);

    let state = conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
        .await
        .expect("load state after rebuild");
    assert_eq!(state.health.as_str(), "ready");
    assert_eq!(
        state.active_generation.as_deref(),
        Some(report.generation.as_str())
    );
    assert_eq!(state.indexed_revision, Some(0));
    assert!(state.lease_owner.is_none());

    let search_req = || ConversationCardSearchRequest {
        query: "test".to_string(),
        record_kind: "chat".to_string(),
        card_kinds: vec![],
        semantic_roles: vec![],
        include_prompts: false,
        include_cards: false,
        include_answers: true,
        adapter_id: None,
        source_id: None,
        project_path: None,
        limit: 10,
        offset: 0,
    };
    let search_res = search_ready_conversation_index_with_pools(
        database.pool(),
        Some(database.pool()),
        &db_path,
        search_req(),
    )
    .await
    .expect("search index");
    assert!(search_res.is_some());

    let mut tx = database.pool().begin().await.expect("begin tx");
    conversations::bump_conversation_search_source_revision_sqlx_tx(&mut tx)
        .await
        .expect("bump revision");
    tx.commit().await.expect("commit tx");

    let search_res_stale = search_ready_conversation_index_with_pools(
        database.pool(),
        Some(database.pool()),
        &db_path,
        search_req(),
    )
    .await
    .expect("search index stale");
    assert!(search_res_stale.is_none());

    let report_v2 = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index v2");
    assert_eq!(report_v2.indexed_revision, 1);
    assert_ne!(report_v2.generation, report.generation);

    let state_v2 =
        conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("load state after rebuild v2");
    assert_eq!(state_v2.health.as_str(), "ready");
    assert_eq!(state_v2.indexed_revision, Some(1));

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[tokio::test]
async fn rebuild_recovers_lease_and_allows_immediate_retry_when_state_read_fails() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let _ = conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
        .await
        .expect("init state");

    sqlx::query(
        r#"
        CREATE TRIGGER corrupt_state_on_lease_acquire
        AFTER UPDATE OF lease_owner ON conversation_search_index_state
        WHEN NEW.lease_owner LIKE 'rebuild-%'
        BEGIN
            UPDATE conversation_search_index_state
            SET schema_version = 'corrupted_schema'
            WHERE id = NEW.id;
        END;
        "#,
    )
    .execute(database.pool())
    .await
    .expect("create test trigger");

    let err = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect_err("rebuild should fail due to state read decoding failure");
    let err_str = err.to_string();
    assert!(
        err_str.contains("corrupted_schema")
            || err_str.to_lowercase().contains("decode")
            || err_str.to_lowercase().contains("mismatched types")
            || err_str.to_lowercase().contains("invalid type")
            || err_str.to_lowercase().contains("type mismatch"),
        "unexpected error: {err_str}"
    );

    sqlx::query("DROP TRIGGER corrupt_state_on_lease_acquire")
        .execute(database.pool())
        .await
        .expect("drop test trigger");
    sqlx::query("UPDATE conversation_search_index_state SET schema_version = 1")
        .execute(database.pool())
        .await
        .expect("restore schema_version");

    let (lease_owner, health): (Option<String>, String) =
        sqlx::query_as("SELECT lease_owner, health FROM conversation_search_index_state")
            .fetch_one(database.pool())
            .await
            .expect("fetch state raw row");
    assert_eq!(health.as_str(), "failed");
    assert!(lease_owner.is_none());

    let retry_report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("immediate retry should succeed because lease was released");
    assert!(!retry_report.generation.is_empty());

    let state_after_retry =
        conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("load state after retry");
    assert_eq!(state_after_retry.health.as_str(), "ready");

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[tokio::test]
async fn rebuild_persists_dual_metric_projection() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let tenant_root = conversation_search_index_root(&db_path);
    let previous = tenant_root.join("generation-previous");
    std::fs::create_dir_all(&previous).expect("create previous generation");
    std::fs::write(previous.join("segment-a"), vec![b'x'; 300])
        .expect("write previous generation payload");
    let stale = tenant_root.join("generation-abandoned.tmp");
    std::fs::create_dir_all(&stale).expect("create stale temporary generation");
    std::fs::write(stale.join("segment-a"), vec![b'x'; 90]).expect("write stale temporary payload");
    age_directory(&stale, Duration::hours(30));

    let report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index");

    let state = conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
        .await
        .expect("load state after rebuild");

    let expected_active =
        crate::engine::directory_size(&tenant_root.join(&report.generation), None)
            .expect("measure active generation");
    let expected_total =
        crate::engine::directory_size(&tenant_root, None).expect("measure tenant root");

    assert_eq!(state.active_size_bytes, expected_active);
    assert_eq!(state.total_disk_bytes, expected_total);
    assert!(
        state.total_disk_bytes >= state.active_size_bytes + 300,
        "total disk usage must include the retained previous generation"
    );
    assert_eq!(state.orphan_generation_count, 0);
    assert!(
        !stale.exists(),
        "stale temporary generation must be reclaimed"
    );
    assert!(previous.is_dir(), "previous generation must be retained");
    assert_eq!(state.size_bytes, state.active_size_bytes);

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().expect("db has parent"));
}

#[tokio::test]
async fn rebuild_reclaims_stale_temporary_generations_and_records_ownership() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let tenant_root = conversation_search_index_root(&db_path);
    let stale = tenant_root.join("generation-abandoned.tmp");
    let fresh = tenant_root.join("generation-inflight.tmp");
    std::fs::create_dir_all(&stale).expect("create stale temp generation");
    std::fs::write(stale.join("meta.json"), b"{}").expect("write stale payload");
    std::fs::create_dir_all(&fresh).expect("create in-flight temp generation");
    age_directory(&stale, Duration::hours(30));

    let report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index");

    assert!(
        !stale.exists(),
        "temporary generation past the grace TTL must be reclaimed"
    );
    assert!(
        fresh.exists(),
        "temporary generation inside the grace TTL must survive"
    );
    assert!(
        tenant_root.join(&report.generation).is_dir(),
        "the published generation must exist"
    );

    let owner_dir = crate::engine::index_root_owner_directory(&db_path);
    let marker =
        crate::engine::read_index_owner_marker(&owner_dir).expect("owner marker must be recorded");
    assert_eq!(
        marker.database_path,
        crate::engine::normalized_database_path(&db_path)
    );
    assert!(!marker.is_orphaned());

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[tokio::test]
async fn legacy_schema_generation_is_not_served_and_is_rebuilt() {
    let db_path = temporary_database_path();
    let database = Database::open_async(&db_path)
        .await
        .expect("open search state database");

    let report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index");
    let tenant_root = conversation_search_index_root(&db_path);
    assert!(tenant_root.join(&report.generation).is_dir());

    let current_schema_version: i64 =
        sqlx::query_scalar("SELECT schema_version FROM conversation_search_index_state")
            .fetch_one(database.pool())
            .await
            .expect("read current schema version");
    sqlx::query("UPDATE conversation_search_index_state SET schema_version = ?1")
        .bind(current_schema_version - 1)
        .execute(database.pool())
        .await
        .expect("pin previous schema version");

    let served = search_ready_conversation_index_with_pools(
        database.pool(),
        Some(database.pool()),
        &db_path,
        ConversationCardSearchRequest {
            query: "test".to_string(),
            record_kind: "session".to_string(),
            card_kinds: vec![],
            semantic_roles: vec![],
            include_prompts: false,
            include_cards: false,
            include_answers: true,
            adapter_id: None,
            source_id: None,
            project_path: None,
            limit: 10,
            offset: 0,
        },
    )
    .await
    .expect("query legacy generation");
    assert!(served.is_none(), "旧代际索引不得被服务");

    advance_conversation_search_index(
        database.pool(),
        &db_path,
        &["session-missing".to_string()],
        None,
    )
    .await
    .expect("advance rebuilds the incompatible generation");

    let state = conversations::load_or_create_conversation_search_index_state_sqlx(database.pool())
        .await
        .expect("load rebuilt state");
    assert!(state.is_compatible());
    assert_eq!(state.health.as_str(), "ready");
    assert_ne!(
        state.active_generation.as_deref(),
        Some(report.generation.as_str()),
        "旧代际必须被整代重建替换，而不是原地继续使用"
    );

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[tokio::test]
async fn batched_rebuild_indexes_more_than_50_sessions_across_multiple_batches() {
    let db_path = temporary_database_path();
    let hook = ConversationsMigrationHook::default();
    let database =
        open_migrated_database_with_hooks(&db_path, DatabasePoolProfile::ResidentHost, &[&hook])
            .await
            .expect("open dual-pool db");
    let wpool = database.write_pool().expect("write pool");

    sqlx::query(
        "INSERT OR IGNORE INTO conversation_adapters (\
            id, name, kind, version, enabled, trust_state, capabilities, input_kinds, created_at, updated_at\
         ) VALUES ('adp-batch', 'Batch', 'external', '1.0.0', 1, 'trusted', '[]', '[]', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z')",
    )
    .execute(wpool)
    .await
    .expect("insert adapter");
    sqlx::query(
        "INSERT OR IGNORE INTO conversation_streams (\
            id, adapter_id, name, kind, location, created_at, updated_at\
         ) VALUES ('src-batch', 'adp-batch', 'Batch Source', 'directory', '/tmp/batch', '2026-12-20T00:00:00Z', '2026-12-20T00:00:00Z')",
    )
    .execute(wpool)
    .await
    .expect("insert stream");

    for i in 0..65 {
        let sid_hint = format!("conversation-session-batch-{i:04}");
        let (canonical, head) = seed_three_tier_session_sqlx(
            wpool,
            &SeedSessionRow {
                kind: ConversationRecordKind::Session,
                id_hint: &sid_hint,
                source_id: "src-batch",
                adapter_id: "adp-batch",
                external_id: &format!("ext-{i}"),
                title: &format!("Batch Session {i} quuxneedle"),
                created_at: "2026-12-20T00:00:00Z",
                imported_at: "2026-12-20T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("insert session");
        seed_three_tier_turn_sqlx(
            wpool,
            &SeedTurnRow {
                kind: ConversationRecordKind::Session,
                session_id: head,
                canonical_session_id: &canonical,
                turn_index: 0,
                prompt: &format!("Question {i} quuxneedle"),
                response: Some(&format!("Answer {i} quuxneedle")),
                started_at: "2026-12-20T00:00:00Z",
                imported_at: "2026-12-20T00:00:00Z",
                ..Default::default()
            },
        )
        .await
        .expect("insert turn");
    }

    let report = rebuild_conversation_search_index_with_pools(
        database.read_pool(),
        wpool,
        &db_path,
        None,
        None,
    )
    .await
    .expect("batched rebuild across 65 sessions");
    assert!(
        report.document_count >= 130,
        "expected docs for all 65 sessions, got {}",
        report.document_count
    );

    let state = conversations::load_or_create_conversation_search_index_state_sqlx(wpool)
        .await
        .expect("load state");
    let gen_path =
        conversation_search_index_root(&db_path).join(state.active_generation.expect("gen"));
    let matched_sessions = search_generation_session_ids(
        &gen_path,
        &ConversationSessionQuery {
            query: "quuxneedle".to_string(),
            record_kind: "session".to_string(),
            adapter_id: None,
            source_id: None,
            project_path: None,
            aggregate_to_parent: true,
        },
    )
    .expect("search sessions");
    assert_eq!(
        matched_sessions.len(),
        65,
        "all 65 sessions across both batches must be indexed"
    );

    database.read_pool().close().await;
    wpool.close().await;
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_index_status_reports_missing_lexical_index() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-status-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;

    let status = app
        .search
        .get_conversation_search_index_status()
        .await
        .expect("load conversation search index status");

    assert_eq!(status.health, "missing");
    assert_eq!(status.source_revision, 0);
    assert_eq!(status.indexed_revision, None);
    assert_eq!(status.supported_modes, vec![SearchRetrievalMode::Lexical]);
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_index_rebuild_publishes_a_ready_generation() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-rebuild-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;

    let report = app
        .search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let status = app
        .search
        .get_conversation_search_index_status()
        .await
        .expect("load rebuilt conversation search index status");

    assert_eq!(report.document_count, 0);
    assert_eq!(report.indexed_revision, 0);
    assert!(!report.generation.is_empty());
    assert_eq!(status.health, "ready");
    assert_eq!(
        status.active_generation.as_deref(),
        Some(report.generation.as_str())
    );
    assert_eq!(status.indexed_revision, Some(status.source_revision));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_index_rebuild_failure_releases_writer_lease() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-failure-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;
    std::fs::write(root.join("conversation-search-index"), "not a directory")
        .expect("block search index directory");

    assert!(app
        .search
        .rebuild_conversation_search_index()
        .await
        .is_err());
    let status = app
        .search
        .get_conversation_search_index_status()
        .await
        .expect("load failed conversation search index status");
    assert_eq!(status.health, "failed");
    assert!(!status.is_rebuilding);
    assert!(status.lease_owner.is_none());
    assert!(status.last_error.is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_uses_ready_tantivy_index_and_hydrates_sqlite_records() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-search-index-query-{}", Uuid::new_v4()));
    let app = TestApp::open(root.join("app.db")).await;
    upsert_export_fixture(&app, &root).await;

    let legacy = app
        .conversations
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![ConversationSearchCardType::new("answer")],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: None,
            include_cards: None,
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search SQLite projection before the derived index exists");
    assert_eq!(legacy.backend, "legacy_scan");
    assert_eq!(legacy.total_count, 1);
    assert_eq!(legacy.hits[0].prompt_title, "Export this");

    let report = app
        .search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    assert_eq!(report.document_count, 3);

    let prompt_hits = app
        .conversations
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Export".to_string(),
            content_types: vec![ConversationSearchCardType::prompt()],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(true),
            include_cards: Some(false),
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search rebuilt conversation index for the prompt document");
    assert_eq!(prompt_hits.backend, "tantivy");
    assert_eq!(prompt_hits.total_count, 1);
    assert_eq!(
        prompt_hits.hits[0].card_type,
        ConversationSearchCardType::prompt()
    );
    assert_eq!(
        prompt_hits.hits[0].block_id,
        format!("{}-prompt", prompt_hits.hits[0].turn_id)
    );
    assert_eq!(
        prompt_hits
            .content_type_counts
            .as_ref()
            .and_then(|counts| counts.get("prompt")),
        Some(&1)
    );
    assert_eq!(
        prompt_hits
            .content_type_counts
            .as_ref()
            .and_then(|counts| counts.get("question")),
        None
    );

    let result = app
        .conversations
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![ConversationSearchCardType::new("answer")],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: None,
            include_cards: None,
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search rebuilt conversation index");

    assert_eq!(result.backend, "tantivy");
    assert_eq!(result.total_count, 1);
    assert_eq!(result.hits[0].part_id, legacy.hits[0].part_id);
    assert_eq!(result.hits[0].card_type, legacy.hits[0].card_type);
    assert_eq!(result.hits[0].prompt_title, "Export this");
    assert_eq!(result.hits[0].snippet, legacy.hits[0].snippet);
    assert!(result.hits[0].snippet.contains("Rust fallback"));
    assert_eq!(
        result
            .content_type_counts
            .as_ref()
            .and_then(|counts| counts.get("answer")),
        Some(&1)
    );
    assert!(result.hits[0]
        .highlight_segments
        .as_ref()
        .is_some_and(|segments| segments.iter().any(|segment| segment.matched)));

    let detail = app
        .conversations
        .get_conversation_turn(ConversationTurnGetParams {
            turn_id: result.hits[0].turn_id.clone(),
        })
        .await
        .expect("load the same persisted Part through the detail DTO");
    let part_id = result.hits[0].part_id.as_deref().expect("answer Part id");
    let node = detail
        .projected_content_nodes
        .iter()
        .find(|node| node.part_id == part_id)
        .expect("detail Content Node for indexed Part");
    assert_eq!(node.node_type, result.hits[0].card_type.as_str());
    assert_eq!(node.semantic_role.as_deref(), Some("answer"));
    assert_eq!(node.content, result.hits[0].snippet);
    assert_eq!(
        result
            .semantic_role_counts
            .as_ref()
            .and_then(|counts| counts.get("answer")),
        Some(&1)
    );

    let session_fragment = asset_core::contracts::id_fragment::conversation_id_fragment(
        &result.hits[0].session.session.id,
    );
    let id_result = app
        .conversations
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: session_fragment,
            content_types: vec![ConversationSearchCardType::new("answer")],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: None,
            include_cards: None,
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search rebuilt conversation index by session id fragment");
    assert_eq!(id_result.backend, "id_lookup");
    assert_eq!(id_result.total_count, 1);
    assert!(id_result.hits[0].snippet.starts_with("Rust fallback"));
    assert!(id_result.hits[0].highlight_segments.is_none());

    app.conversations
        .update_conversation_part_translation(ConversationPartTranslationUpdateParams {
            record_kind: Some("session".to_string()),
            part_id: result.hits[0].part_id.clone().expect("answer part id"),
            translated_text: "Rust 回退不应出现".to_string(),
        })
        .await
        .expect("update indexed conversation part");
    let fallback = app
        .conversations
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "Rust fallback".to_string(),
            content_types: vec![ConversationSearchCardType::new("answer")],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: None,
            include_cards: None,
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(20),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("fall back after indexed content changes");
    assert_eq!(fallback.backend, "legacy_scan");
    assert_eq!(
        app.search
            .get_conversation_search_index_status()
            .await
            .expect("load stale status")
            .health,
        "stale"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_session_list_uses_tantivy_and_keeps_body_hits_when_index_is_unusable() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-session-doc-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;
    upsert_export_fixture(&app, &root).await;
    app.search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let status = app
        .search
        .get_conversation_search_index_status()
        .await
        .expect("load search index status");
    assert_eq!(status.health, "ready");

    let params = || ConversationSessionListParams {
        adapter_id: None,
        source_id: None,
        query: Some("Rust fallback".to_string()),
        limit: Some(20),
        offset: Some(0),
        ..Default::default()
    };
    let indexed = app
        .conversations
        .list_conversation_sessions(params())
        .await
        .expect("list sessions through the index");
    assert_eq!(indexed.len(), 1, "Session 文档必须让正文命中走索引");

    conversations::mark_conversation_search_index_unusable_sqlx(app.pool(), "test-forced-unusable")
        .await
        .expect("mark index unusable");
    let fallback = app
        .conversations
        .list_conversation_sessions(params())
        .await
        .expect("list sessions through the fact fallback");
    assert_eq!(fallback.len(), 1, "回退不得退化为仅标题匹配");
    assert_eq!(fallback[0].session.id, indexed[0].session.id);

    let title_only = app
        .conversations
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Export this".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions by title");
    assert_eq!(title_only.len(), 1, "标题匹配与正文集合互不影响");

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_incremental_advance_is_scoped_and_idempotent() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-advance-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;
    upsert_export_fixture(&app, &root).await;
    let rebuilt = app
        .search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let session_ids = conversations::search_session_ids_by_corpus_sqlx(
        app.pool(),
        ConversationRecordKind::Session,
        "Rust fallback",
        true,
    )
    .await
    .expect("resolve changed session ids");
    assert_eq!(session_ids.len(), 1);

    for _ in 0..2 {
        advance_conversation_search_index(app.pool(), &app.db_path, &session_ids, None)
            .await
            .expect("advance conversation search index");
    }

    let status = app
        .search
        .get_conversation_search_index_status()
        .await
        .expect("load search index status after advance");
    assert_eq!(status.health, "ready");
    assert_eq!(status.indexed_revision, Some(status.source_revision));
    assert_eq!(
        status.document_count, rebuilt.document_count,
        "重放同一批会话不得产生重复文档"
    );

    let hits = app
        .conversations
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Rust fallback".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions after incremental advance");
    assert_eq!(hits.len(), 1);

    let _ = std::fs::remove_dir_all(root);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn conversation_search_advance_overflows_into_a_controlled_rebuild() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-index-overflow-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;
    upsert_export_fixture(&app, &root).await;
    let rebuilt = app
        .search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");

    let overflow_ids = (0..513)
        .map(|index| format!("overflow-session-{index}"))
        .collect::<Vec<_>>();
    advance_conversation_search_index(app.pool(), &app.db_path, &overflow_ids, None)
        .await
        .expect("advance over the incremental boundary");

    let status = app
        .search
        .get_conversation_search_index_status()
        .await
        .expect("load search index status after overflow");
    assert_eq!(status.health, "ready");
    assert_eq!(status.indexed_revision, Some(status.source_revision));
    assert_eq!(
        status.document_count, rebuilt.document_count,
        "整代重建必须按当前事实重算，不得因越界批次引入幻影文档"
    );

    let hits = app
        .conversations
        .list_conversation_sessions(ConversationSessionListParams {
            adapter_id: None,
            source_id: None,
            query: Some("Rust fallback".to_string()),
            limit: Some(20),
            offset: Some(0),
            ..Default::default()
        })
        .await
        .expect("list sessions after overflow rebuild");
    assert_eq!(hits.len(), 1);

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn indexed_search_excludes_raw_shell_command_text() {
    let root =
        std::env::temp_dir().join(format!("assetiweave-search-raw-shell-{}", Uuid::new_v4()));
    let app = TestApp::open(root.join("app.db")).await;
    let adapter_id = "codex-shell-filter";
    let source_id = "codex-shell-filter-source";
    let now = "2026-01-01T00:00:00Z".to_string();
    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
        name: "Codex Shell Filter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: None,
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: Vec::new(),
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Codex Shell Filter Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let raw_command = "printf '%s\\n' '--- inspect ---'; rg 'quoted && value' ./src | sed 's/;/|/' && git status --short > /tmp/status.txt";
    let session = NormalizedConversationSession {
        external_id: "shell-session".to_string(),
        title: Some("Shell Filter".to_string()),
        project_path: Some(root.join("project").to_string_lossy().to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-1".to_string()),
            turn_index: 0,
            prompt: "Run status".to_string(),
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::Tool,
                    kind: ConversationPartKind::Command,
                    text: Some(raw_command.to_string()),
                    language: None,
                    command: Some(raw_command.to_string()),
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: Some("exec".to_string()),
                    source_execution_id: Some("codex-shell-execution".to_string()),
                    content_card: None,
                    metadata_json: Some(
                        r#"{"command_label":"exec","renderer":"command","content_card":{"type":"codex.command","renderer":"command"}}"#.to_string(),
                    ),
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("All clean".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: Some(
                        r#"{"content_card":{"type":"answer","format":"markdown"}}"#.to_string(),
                    ),
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    conversations::upsert_conversation_adapter_sqlx(app.pool(), &adapter)
        .await
        .expect("upsert adapter");
    app.conversations
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .expect("enable adapter");
    upsert_conversation_stream_sqlx(app.pool(), &source)
        .await
        .expect("upsert source");
    import_conversation_sessions_sqlx(app.pool(), &source, &[session], false)
        .await
        .expect("import session");

    let report = app
        .search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild raw shell search index");
    assert_eq!(
        report.document_count, 4,
        "高信号语料只保留提问 / 最终回答 / 命令语义标签，并额外有一份 Session 聚合文档"
    );
    let indexed_command_search = app
        .conversations
        .search_conversation_records(ConversationSearchParams {
            record_kind: Some("session".to_string()),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: "git status --short".to_string(),
            content_types: vec![ConversationSearchCardType::new("codex.command")],
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: Some(false),
            include_cards: Some(true),
            include_answers: None,
            since: None,
            until: None,
            timeline: false,
            limit: Some(10),
            offset: Some(0),
            search_options: None,
        })
        .await
        .expect("search raw shell command Part in Tantivy");
    assert_eq!(indexed_command_search.backend, "tantivy");
    assert_eq!(
        indexed_command_search.total_count, 0,
        "原始命令正文属于终端噪音，不得进入检索语料"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn indexed_search_include_answers_filters_only_the_turn_answer() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-search-indexed-answers-{}",
        Uuid::new_v4()
    ));
    let app = TestApp::open(root.join("app.db")).await;
    let adapter_id = "fixture-contract";
    let source_id = "fixture-contract-source";
    let now = "2026-01-01T00:00:00Z".to_string();
    let adapter = ConversationAdapter {
        id: adapter_id.to_string(),
        name: "Fixture contract adapter".to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled: true,
        manifest_path: Some(
            root.join("fixture-contract.json")
                .to_string_lossy()
                .to_string(),
        ),
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: Vec::new(),
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let source = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: "Fixture contract source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: root.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let part = |kind: ConversationPartKind, text: &str, card_type: &str, role: &str| {
        NormalizedConversationPart {
            role: ConversationPartRole::Assistant,
            kind,
            text: Some(text.to_string()),
            language: None,
            command: None,
            cwd: None,
            status: None,
            exit_code: None,
            command_label: None,
            source_execution_id: None,
            content_card: None,
            metadata_json: Some(format!(
                r#"{{"content_card":{{"type":"{card_type}","semantic_role":"{role}","format":"markdown"}}}}"#
            )),
        }
    };
    let session = NormalizedConversationSession {
        external_id: "contract-session".to_string(),
        title: Some("Contract Fixture".to_string()),
        project_path: Some(root.join("project").to_string_lossy().to_string()),
        turns: vec![NormalizedConversationTurn {
            external_id: Some("turn-1".to_string()),
            turn_index: 0,
            prompt: "shared evidence prompt".to_string(),
            parts: vec![
                part(
                    ConversationPartKind::Text,
                    "shared evidence answer",
                    "fixture.answer",
                    "answer",
                ),
                part(
                    ConversationPartKind::Tool,
                    "shared evidence ambient",
                    "antigravity.ambient",
                    "ambient",
                ),
                part(
                    ConversationPartKind::Tool,
                    "shared evidence toolbox",
                    "fixture.toolbox",
                    "tool",
                ),
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    conversations::upsert_conversation_adapter_sqlx(app.pool(), &adapter)
        .await
        .expect("upsert contract adapter");
    app.conversations
        .declare_adapter_plugin_enabled(&adapter.id)
        .await
        .expect("declare contract adapter enabled");
    upsert_conversation_stream_sqlx(app.pool(), &source)
        .await
        .expect("upsert contract source");
    import_conversation_sessions_sqlx(app.pool(), &source, &[session], false)
        .await
        .expect("import contract sessions");

    app.search
        .rebuild_conversation_search_index()
        .await
        .expect("rebuild conversation search index");
    let indexed = app
        .conversations
        .search_conversation_records(contract_search_params("shared evidence"))
        .await
        .expect("search indexed corpus");
    assert_eq!(indexed.backend, "tantivy");
    assert!(indexed
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "answer"));

    let mut indexed_without_answers = contract_search_params("shared evidence");
    indexed_without_answers.include_answers = Some(false);
    let indexed_without_answers = app
        .conversations
        .search_conversation_records(indexed_without_answers)
        .await
        .expect("search indexed corpus excluding answers");
    assert_eq!(indexed_without_answers.backend, "tantivy");
    assert!(!indexed_without_answers
        .hits
        .iter()
        .any(|hit| hit.card_type.as_str() == "answer"));
    assert_eq!(indexed_without_answers.total_count, 1);

    let mut indexed_answers_only = contract_search_params("shared evidence");
    indexed_answers_only.include_prompts = Some(false);
    indexed_answers_only.include_cards = Some(false);
    indexed_answers_only.include_answers = Some(true);
    let indexed_answers_only = app
        .conversations
        .search_conversation_records(indexed_answers_only)
        .await
        .expect("search indexed corpus answers only");
    assert_eq!(indexed_answers_only.backend, "tantivy");
    assert_eq!(indexed_answers_only.total_count, 1);
    assert_eq!(indexed_answers_only.hits[0].card_type.as_str(), "answer");

    let mut indexed_skeleton = contract_search_params("shared evidence");
    indexed_skeleton.include_prompts = Some(true);
    indexed_skeleton.include_cards = Some(false);
    indexed_skeleton.include_answers = Some(true);
    let indexed_skeleton = app
        .conversations
        .search_conversation_records(indexed_skeleton)
        .await
        .expect("search indexed corpus prompt + answer");
    assert_eq!(indexed_skeleton.backend, "tantivy");
    assert_eq!(indexed_skeleton.total_count, 2);

    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread")]
async fn pipeline_merge_bumps_state_revisions_and_advances_tantivy_via_event_dispatcher() {
    let dir = tempfile::TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let peer_path = dir.path().join("peer.db");
    seed_searchable_db(&target_path, "base-ext", "alphaanchor").await;
    seed_searchable_db(&peer_path, "peer-ext", "zephyrmerge493").await;

    let app = TestApp::open(target_path.clone()).await;
    app.search
        .rebuild_conversation_search_index()
        .await
        .expect("build initial tantivy index");

    let consumers: Vec<Arc<dyn DomainEventConsumer>> =
        vec![Arc::new(SearchIndexAdvanceConsumer::new(app.db.clone()))];
    app.kernel
        .start_event_dispatcher(consumers)
        .await
        .expect("start event dispatcher");

    let rev_before = load_state_revisions_sqlx(app.db.read_pool())
        .await
        .unwrap()
        .revision(StateDomain::Conversations);

    let handle = app
        .conversations
        .start_conversation_database_merge_task(ConversationDatabaseMergeParams {
            peer_db_path: peer_path.to_string_lossy().to_string(),
            dry_run: false,
            yes: true,
        })
        .expect("start merge task");
    let snap = handle
        .wait_until_finished(app.kernel.task_runtime())
        .await
        .expect("merge task snapshot");
    assert_eq!(snap.state, TaskState::Succeeded);
    assert_eq!(snap.stages.len(), 3);
    assert!(snap
        .stages
        .iter()
        .all(|s| s.status == StageStatus::Succeeded));

    let report: ConversationDatabaseMergeReport =
        serde_json::from_value(snap.result.expect("merge task result")).unwrap();
    assert_eq!(report.conversations.sessions_inserted, 1);
    assert!(report.state_revision_bumped);
    assert_eq!(report.index_status, "event_dispatched");

    let rev_after = load_state_revisions_sqlx(app.db.read_pool())
        .await
        .unwrap()
        .revision(StateDomain::Conversations);
    assert_eq!(rev_after, rev_before + 1);

    let mut found = false;
    for _ in 0..100 {
        if let Ok(Some(matches)) = search_ready_conversation_index_with_pools(
            app.db.read_pool(),
            Some(app.db.write_pool().unwrap()),
            &target_path,
            ConversationCardSearchRequest {
                query: "zephyrmerge493".to_string(),
                record_kind: "session".to_string(),
                card_kinds: vec![],
                semantic_roles: vec![],
                include_prompts: true,
                include_cards: true,
                include_answers: true,
                adapter_id: None,
                source_id: None,
                project_path: None,
                limit: 10,
                offset: 0,
            },
        )
        .await
        {
            if !matches.hits.is_empty() {
                found = true;
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(
        found,
        "newly merged session must become searchable in Tantivy via EventDispatcher"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn standalone_merge_without_dispatcher_advances_tantivy_synchronously() {
    let dir = tempfile::TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let peer_path = dir.path().join("peer.db");
    seed_searchable_db(&target_path, "base-ext", "baselinekeyword").await;
    seed_searchable_db(&peer_path, "peer-ext", "solsticecli493").await;

    let app = TestApp::open(target_path.clone()).await;
    app.search
        .rebuild_conversation_search_index()
        .await
        .expect("build initial tantivy index");

    let report = app
        .conversations
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: peer_path.to_string_lossy().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .expect("standalone merge");
    assert_eq!(report.index_status, "ready");
    assert_eq!(report.conversations.sessions_inserted, 1);

    let hits = search_ready_conversation_index_with_pools(
        app.db.read_pool(),
        Some(app.db.write_pool().unwrap()),
        &target_path,
        ConversationCardSearchRequest {
            query: "solsticecli493".to_string(),
            record_kind: "session".to_string(),
            card_kinds: vec![],
            semantic_roles: vec![],
            include_prompts: true,
            include_cards: true,
            include_answers: true,
            adapter_id: None,
            source_id: None,
            project_path: None,
            limit: 10,
            offset: 0,
        },
    )
    .await
    .expect("search")
    .expect("ready index");
    assert!(!hits.hits.is_empty());
}
