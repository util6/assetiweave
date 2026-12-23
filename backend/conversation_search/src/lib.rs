#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Conversation full-text search vertical slice (ADR-0029 / #520).
//!
//! Default-private submodules with curated `pub use` re-exports only.
//! Exclusively owns `tantivy` and `tantivy-jieba`; executes zero direct SQL DML
//! (all state mutations go through `conversations`'s curated repository primitives).

mod engine;
mod event_handlers;
mod service;
mod storage_maintenance;

pub use asset_core::contracts::conversation_search_port::{
    ConversationCardSearchRequest, ConversationSearchIndexRebuildReport,
    ConversationSearchIndexStatus, ConversationSearchMatch, ConversationSearchMatches,
    ConversationSearchPort, ConversationSessionSearchRequest, NoopConversationSearchPort,
    SearchRetrievalMode,
};
pub use engine::gc::{
    cleanup_old_generations, cleanup_old_generations_at, cleanup_orphan_temporary_generations,
    reclaim_orphan_index_roots, reclaim_orphan_index_roots_at, ORPHAN_INDEX_ROOT_QUIET_TTL,
    ORPHAN_TMP_TTL,
};
pub use engine::ownership::write_index_owner_marker;
pub use engine::storage::{
    conversation_search_index_hash, conversation_search_index_root, measure_index_disk_usage,
    migrate_legacy_default_search_index_dir_if_needed,
};
pub use engine::{
    search_generation_index, search_generation_session_ids, ConversationCardQuery,
    ConversationSessionQuery,
};
pub use event_handlers::SearchIndexAdvanceConsumer;
pub use service::ConversationSearchService;
