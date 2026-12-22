use super::*;
use crate::backend::application::conversations::{conversation_search, SearchIndexAdvanceConsumer};
use crate::backend::domain::conversations::ConversationRecordKind;
use crate::backend::domain::StateDomain;
use crate::backend::infrastructure::agent_execution::unconfigured_execution_port;
use crate::backend::infrastructure::events::DomainEventConsumer;
use crate::backend::infrastructure::runtime::AppRuntime;
use crate::backend::infrastructure::tasks::StageStatus;
use crate::backend::store::conversations::three_tier::test_seed::{
    seed_three_tier_session_sqlx, seed_three_tier_turn_sqlx, SeedSessionRow, SeedTurnRow,
};
use crate::backend::store::database_pool::{open_migrated_database, DatabasePoolProfile};
use crate::backend::store::load_state_revisions_sqlx;
use std::sync::Arc;
use tempfile::TempDir;

async fn seed_searchable_db(path: &std::path::Path, ext_id: &str, keyword: &str) {
    let db = open_migrated_database(path, DatabasePoolProfile::ResidentHost)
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

#[tokio::test(flavor = "multi_thread")]
async fn pipeline_merge_bumps_state_revisions_and_advances_tantivy_via_event_dispatcher() {
    let dir = TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let peer_path = dir.path().join("peer.db");
    seed_searchable_db(&target_path, "base-ext", "alphaanchor").await;
    seed_searchable_db(&peer_path, "peer-ext", "zephyrmerge493").await;

    let db = open_migrated_database(&target_path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let runtime_config = Arc::new(
        crate::backend::infrastructure::runtime::RuntimeConfig::for_isolated_db(
            target_path.clone(),
        ),
    );
    let initial_settings =
        crate::backend::application::system::settings_persistence::load_or_import_app_settings_sqlx(
            db.pool(),
        )
        .await
        .unwrap_or_else(|_| serde_json::json!({}));
    let runtime = AppRuntime::bootstrap_with_database(
        target_path.clone(),
        db.clone(),
        dir.path().join("target-providers"),
        crate::backend::infrastructure::target_catalog::TargetCatalog::builtin()
            .expect("builtin target catalog"),
        Vec::new(),
        runtime_config,
        initial_settings,
    )
    .await
    .expect("bootstrap resident runtime");
    let service = AppService::from_runtime(&runtime);
    service
        .rebuild_conversation_search_index()
        .await
        .expect("build initial tantivy index");

    let consumers: Vec<Arc<dyn DomainEventConsumer>> =
        vec![Arc::new(SearchIndexAdvanceConsumer::new(db.clone()))];
    runtime
        .start_event_dispatcher(consumers)
        .await
        .expect("start event dispatcher");

    let rev_before = load_state_revisions_sqlx(db.read_pool())
        .await
        .unwrap()
        .revision(StateDomain::Conversations);

    let handle = service
        .start_conversation_database_merge_task(ConversationDatabaseMergeParams {
            peer_db_path: peer_path.to_string_lossy().to_string(),
            dry_run: false,
            yes: true,
        })
        .expect("start merge task");
    let snap = handle
        .wait_until_finished(runtime.task_runtime())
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

    let rev_after = load_state_revisions_sqlx(db.read_pool())
        .await
        .unwrap()
        .revision(StateDomain::Conversations);
    assert_eq!(rev_after, rev_before + 1);

    // Wait for EventDispatcher -> SearchIndexAdvanceConsumer to advance Tantivy.
    let mut found = false;
    for _ in 0..100 {
        if let Ok(Some(matches)) = conversation_search::search_ready_conversation_index_with_pools(
            service.read_pool(),
            Some(db.write_pool().unwrap()),
            &target_path,
            "zephyrmerge493".to_string(),
            "session".to_string(),
            vec![],
            vec![],
            true,
            true,
            true,
            None,
            None,
            None,
            10,
            0,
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
    let dir = TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let peer_path = dir.path().join("peer.db");
    seed_searchable_db(&target_path, "base-ext", "baselinekeyword").await;
    seed_searchable_db(&peer_path, "peer-ext", "solsticecli493").await;

    let db = open_migrated_database(&target_path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let runtime = AppRuntime::for_test(
        target_path.clone(),
        db.clone(),
        unconfigured_execution_port(),
    )
    .await;
    let service = AppService::from_runtime(&runtime);
    service
        .rebuild_conversation_search_index()
        .await
        .expect("build initial tantivy index");

    let report = service
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: peer_path.to_string_lossy().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .expect("standalone merge");
    assert_eq!(report.index_status, "ready");
    assert_eq!(report.conversations.sessions_inserted, 1);

    let hits = conversation_search::search_ready_conversation_index_with_pools(
        service.read_pool(),
        Some(db.write_pool().unwrap()),
        &target_path,
        "solsticecli493".to_string(),
        "session".to_string(),
        vec![],
        vec![],
        true,
        true,
        true,
        None,
        None,
        None,
        10,
        0,
    )
    .await
    .expect("search")
    .expect("ready index");
    assert!(!hits.hits.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn dry_run_preview_does_not_mutate_db_or_bump_revisions() {
    let dir = TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let peer_path = dir.path().join("peer.db");
    seed_searchable_db(&target_path, "base-ext", "baseword").await;
    seed_searchable_db(&peer_path, "peer-ext", "previewonlyword").await;

    let db = open_migrated_database(&target_path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let runtime = AppRuntime::for_test(
        target_path.clone(),
        db.clone(),
        unconfigured_execution_port(),
    )
    .await;
    let service = AppService::from_runtime(&runtime);
    let rev_before = load_state_revisions_sqlx(db.read_pool())
        .await
        .unwrap()
        .revision(StateDomain::Conversations);

    let r1 = service
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: peer_path.to_string_lossy().to_string(),
            dry_run: false,
            yes: false,
        })
        .await
        .unwrap();
    assert!(r1.dry_run);
    assert_eq!(r1.conversations.sessions_inserted, 1);
    assert_eq!(r1.index_status, "dry_run");

    let r2 = service
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: peer_path.to_string_lossy().to_string(),
            dry_run: true,
            yes: true,
        })
        .await
        .unwrap();
    assert!(r2.dry_run);
    assert!(!r2.state_revision_bumped);

    let rev_after = load_state_revisions_sqlx(db.read_pool())
        .await
        .unwrap()
        .revision(StateDomain::Conversations);
    assert_eq!(rev_after, rev_before);

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions")
        .fetch_one(db.read_pool())
        .await
        .unwrap();
    assert_eq!(count, 1);
}
