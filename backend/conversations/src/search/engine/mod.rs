mod collectors;
#[allow(clippy::module_inception)]
mod engine;
pub mod gc;
pub mod ownership;
mod query_builder;
mod schema;
pub mod storage;

pub use engine::{ConversationCardQuery, ConversationSearchDocument, ConversationSessionQuery};
#[allow(unused_imports)]
pub use gc::{
    cleanup_old_generations, cleanup_orphan_temporary_generations, reclaim_orphan_index_roots,
    GenerationCleanupReport, IndexRootReclaimReport, ORPHAN_INDEX_ROOT_QUIET_TTL, ORPHAN_TMP_TTL,
};
#[allow(unused_imports)]
pub use ownership::{
    normalized_database_path, read_index_owner_marker, write_index_owner_marker, IndexOwnerMarker,
};
#[allow(unused_imports)]
pub use storage::{
    apply_session_documents_to_generation, conversation_search_index_base,
    conversation_search_index_hash, conversation_search_index_root, directory_size,
    ensure_rebuild_not_cancelled, evict_cached_index, index_root_owner_directory,
    materialize_index_generation, migrate_legacy_default_search_index_dir_if_needed,
    search_generation_index, search_generation_session_ids, set_private_directory_permissions,
    MaterializedGeneration, StreamingIndexGeneration,
};
