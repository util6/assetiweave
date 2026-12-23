#[cfg(test)]
use crate::test_harness::AppService;

use super::*;
use crate::model::ConversationRecordKind;
use crate::storage::three_tier::test_seed::{
    seed_three_tier_session_sqlx, seed_three_tier_turn_sqlx, SeedSessionRow, SeedTurnRow,
};
use crate::test_harness::open_migrated_database;
use crate::test_harness::TestHost;
use asset_core::contracts::conversation_search_port::{
    ConversationCardSearchRequest, ConversationSearchIndexRebuildReport,
    ConversationSearchIndexStatus, ConversationSearchMatches, ConversationSearchPort,
    ConversationSessionSearchRequest, NoopConversationSearchPort,
};
use asset_core::contracts::execution::unconfigured_execution_port;
use asset_core::contracts::StateDomain;
use asset_core::db::database_pool::DatabasePoolProfile;
use asset_core::db::load_state_revisions_sqlx;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

#[derive(Default)]
struct RecordingSearchPort {
    advanced_session_ids: Mutex<Vec<Vec<String>>>,
}

#[async_trait::async_trait]
impl ConversationSearchPort for RecordingSearchPort {
    async fn rebuild_index(
        &self,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        NoopConversationSearchPort.rebuild_index(cancellation).await
    }

    async fn advance_index(
        &self,
        session_ids: &[String],
        _consumer_offset: Option<(&str, i64)>,
    ) -> AppResult<()> {
        self.advanced_session_ids
            .lock()
            .unwrap()
            .push(session_ids.to_vec());
        Ok(())
    }

    async fn get_index_status(&self) -> AppResult<ConversationSearchIndexStatus> {
        NoopConversationSearchPort.get_index_status().await
    }

    async fn ensure_index_current(&self) -> AppResult<bool> {
        Ok(false)
    }

    async fn search_session_ids(
        &self,
        _request: ConversationSessionSearchRequest,
    ) -> AppResult<Option<Vec<String>>> {
        Ok(None)
    }

    async fn search_cards(
        &self,
        _request: ConversationCardSearchRequest,
    ) -> AppResult<Option<ConversationSearchMatches>> {
        Ok(None)
    }
}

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
async fn standalone_merge_without_dispatcher_delegates_advance_to_search_port() {
    let dir = TempDir::new().unwrap();
    let target_path = dir.path().join("target.db");
    let peer_path = dir.path().join("peer.db");
    seed_searchable_db(&target_path, "base-ext", "baselinekeyword").await;
    seed_searchable_db(&peer_path, "peer-ext", "solsticecli493").await;

    let db = open_migrated_database(&target_path, DatabasePoolProfile::ResidentHost)
        .await
        .unwrap();
    let runtime = TestHost::for_test(
        target_path.clone(),
        db.clone(),
        unconfigured_execution_port(),
    )
    .await;
    let recorder = Arc::new(RecordingSearchPort::default());
    let service = AppService::from_runtime(&runtime).with_search_port(recorder.clone());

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
    let recorded = recorder.advanced_session_ids.lock().unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].len(), 1);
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
    let runtime = TestHost::for_test(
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
