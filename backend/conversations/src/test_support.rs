//! Test-support helpers exported under `cfg(any(test, feature = "test-support"))`.

pub use crate::adapters::runner::test_fixtures;
pub use crate::adapters::runner::test_fixtures::copy_builtin_adapter;
pub use crate::adapters::runner::{
    read_source_sessions_incrementally_with_adapter, read_source_sessions_with_adapter,
    register_external_adapter, try_run_external_adapter,
};
pub use crate::pricing::pricing_fetcher::TieredFetchOutcome;
pub use crate::storage::three_tier::test_seed::{
    load_canonical_session_id_by_external_sqlx, load_canonical_session_id_by_source_external_sqlx,
    load_canonical_session_ids_sqlx, open_pre_492_pool, seed_three_tier_session_sqlx,
    seed_three_tier_turn_sqlx, SeedSessionRow, SeedTurnRow,
};
pub use crate::storage::three_tier::{decode_turn_doc_row, decode_turn_qa_row};
pub use crate::storage::{
    import_conversation_sessions_sqlx, list_conversation_streams_sqlx,
    load_conversation_stream_sqlx, upsert_conversation_stream_sqlx,
};
pub use crate::sync::conversation_sync_pipeline::ConversationSyncOptions;

pub async fn create_test_pool() -> sqlx::SqlitePool {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-conversations-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let hook = crate::maintenance::migration_hook::ConversationsMigrationHook::default();
    asset_core::db::open_migrated_pool_with_hooks(&dir.join("app.db"), &[&hook])
        .await
        .expect("open migrated conversations test pool")
}
