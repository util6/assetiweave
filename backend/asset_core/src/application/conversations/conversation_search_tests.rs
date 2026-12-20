use super::*;
use crate::backend::domain::ConversationRecordKind;
use crate::backend::store::Database;
use std::path::PathBuf;
use uuid::Uuid;

fn temporary_database_path() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("assetiweave-test-{}", Uuid::new_v4()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join("test.sqlite")
}

#[test]
fn status_projection_exposes_dual_metric_fields() {
    use crate::backend::store::{ConversationSearchIndexHealth, ConversationSearchIndexState};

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
    // `size_bytes` 是活跃代体积的兼容别名，不得与新口径漂移。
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
    let acquired = crate::backend::store::try_acquire_conversation_search_writer_lease_sqlx(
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

    // 初始状态
    let initial_status =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("load initial state");
    assert_eq!(initial_status.source_revision, 0);

    // 执行第一次 rebuild
    let report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index");

    assert!(!report.generation.is_empty());
    assert_eq!(report.indexed_revision, 0);

    let state =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("load state after rebuild");
    assert_eq!(state.health.as_str(), "ready");
    assert_eq!(
        state.active_generation.as_deref(),
        Some(report.generation.as_str())
    );
    assert_eq!(state.indexed_revision, Some(0));
    assert!(state.lease_owner.is_none());

    // 验证搜索就绪
    let search_res = search_ready_conversation_index(
        database.pool(),
        &db_path,
        "test".to_string(),
        "chat".to_string(),
        vec![],
        vec![],
        false,
        false,
        true,
        None,
        None,
        None,
        10,
        0,
    )
    .await
    .expect("search index");
    assert!(search_res.is_some());

    // 模拟版本升级或源版本增加
    let mut tx = database.pool().begin().await.expect("begin tx");
    crate::backend::store::bump_conversation_search_source_revision_sqlx_tx(&mut tx)
        .await
        .expect("bump revision");
    tx.commit().await.expect("commit tx");

    // source revision 增加后，索引处于 stale，search_ready_conversation_index 应返回 None
    let search_res_stale = search_ready_conversation_index(
        database.pool(),
        &db_path,
        "test".to_string(),
        "chat".to_string(),
        vec![],
        vec![],
        false,
        false,
        true,
        None,
        None,
        None,
        10,
        0,
    )
    .await
    .expect("search index stale");
    assert!(search_res_stale.is_none());

    // 再次 rebuild 更新至新 revision
    let report_v2 = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("rebuild index v2");
    assert_eq!(report_v2.indexed_revision, 1);
    assert_ne!(report_v2.generation, report.generation);

    let state_v2 =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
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

    // 初始状态
    let _ =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("init state");

    // 创建 SQLite 触发器：在 lease_owner 被更新（即成功获取写租约）后，立即破坏 schema_version
    // 使得随后的状态读取无法解码 i64，精准模拟“取得租约后内部读取状态失败”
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

    // 第一次 rebuild：成功获取租约，但随后读取状态解码失败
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

    // 删除触发器并恢复合法的 schema_version
    sqlx::query("DROP TRIGGER corrupt_state_on_lease_acquire")
        .execute(database.pool())
        .await
        .expect("drop test trigger");
    sqlx::query("UPDATE conversation_search_index_state SET schema_version = 1")
        .execute(database.pool())
        .await
        .expect("restore schema_version");

    // 验证租约已被清理，health 被置为 failed，lease_owner 为 NULL
    let (lease_owner, health): (Option<String>, String) =
        sqlx::query_as("SELECT lease_owner, health FROM conversation_search_index_state")
            .fetch_one(database.pool())
            .await
            .expect("fetch state raw row");
    assert_eq!(health.as_str(), "failed");
    assert!(lease_owner.is_none());

    // 第二次 rebuild：可以立即再次重建，而不会因为租约泄漏报 Conflict ("already being rebuilt")
    let retry_report = rebuild_conversation_search_index(database.pool(), &db_path)
        .await
        .expect("immediate retry should succeed because lease was released");
    assert!(!retry_report.generation.is_empty());

    let state_after_retry =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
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

    let state =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
            .await
            .expect("load state after rebuild");

    let expected_active = crate::backend::infrastructure::search::conversation::directory_size(
        &tenant_root.join(&report.generation),
        None,
    )
    .expect("measure active generation");
    let expected_total =
        crate::backend::infrastructure::search::conversation::directory_size(&tenant_root, None)
            .expect("measure tenant root");

    assert_eq!(state.active_size_bytes, expected_active);
    assert_eq!(state.total_disk_bytes, expected_total);
    assert!(
        state.total_disk_bytes >= state.active_size_bytes + 300,
        "total disk usage must include the retained previous generation"
    );
    // 过期 `.tmp` 已被回收，上一代与活跃代之外不应再有孤儿子代。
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

/// 把目录 mtime 拨到 `age` 之前，用于模拟中断重建遗留的临时代。
fn age_directory(path: &std::path::Path, age: Duration) {
    let modified = std::time::SystemTime::now()
        .checked_sub(age.to_std().expect("duration fits"))
        .expect("subtract age from now");
    std::fs::File::open(path)
        .expect("open directory handle")
        .set_modified(modified)
        .expect("set directory mtime");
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

    let owner_dir =
        crate::backend::infrastructure::search::conversation::index_root_owner_directory(&db_path);
    let marker =
        crate::backend::infrastructure::search::conversation::read_index_owner_marker(&owner_dir)
            .expect("owner marker must be recorded");
    assert_eq!(
        marker.database_path,
        crate::backend::infrastructure::search::conversation::normalized_database_path(&db_path)
    );
    assert!(!marker.is_orphaned());

    drop(database);
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

/// 上一代 schema 的磁盘代际即使物理存在，也不得被继续服务；下一次推进必须整代重建。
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
    // 模拟存量库：磁盘上是旧字段名的代际，状态记录的是上一代 schema 版本。
    sqlx::query("UPDATE conversation_search_index_state SET schema_version = ?1")
        .bind(current_schema_version - 1)
        .execute(database.pool())
        .await
        .expect("pin previous schema version");

    let served = search_ready_conversation_index(
        database.pool(),
        &db_path,
        "test".to_string(),
        "session".to_string(),
        vec![],
        vec![],
        false,
        false,
        true,
        None,
        None,
        None,
        10,
        0,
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

    let state =
        crate::backend::store::load_or_create_conversation_search_index_state_sqlx(database.pool())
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
    let database = crate::backend::store::open_migrated_database(
        &db_path,
        crate::backend::store::DatabasePoolProfile::ResidentHost,
    )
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
        let (canonical, head) = crate::backend::store::test_support::seed_three_tier_session_sqlx(
            wpool,
            &crate::backend::store::test_support::SeedSessionRow {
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
        crate::backend::store::test_support::seed_three_tier_turn_sqlx(
            wpool,
            &crate::backend::store::test_support::SeedTurnRow {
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

    let state = crate::backend::store::load_or_create_conversation_search_index_state_sqlx(wpool)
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
