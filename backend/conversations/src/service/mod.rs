pub mod card_translation;
pub mod conversation_cleanup;
pub mod conversation_cleanup_candidates;
pub mod conversation_last_sync;
pub(crate) mod conversation_legacy_reprojection;
pub mod conversation_maintenance;
pub mod conversation_maintenance_ops;
pub mod conversation_merge;
pub mod conversation_records;
pub mod conversation_storage;
pub mod conversation_streams;
pub mod conversation_sync_contract;
pub(crate) mod conversation_sync_outcome;
pub mod conversation_sync_pipeline;
pub mod conversation_sync_support;
pub mod managed_stream_port;
pub mod params;
pub(crate) mod prelude;
pub mod runtime;
#[allow(clippy::module_inception)]
pub mod service;

#[allow(unused_imports)]
pub use crate::adapters::runner::{
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ExternalAdapterRegisterParams, ExternalAdapterRunResult,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult, ExternalAdapterTryRunParams,
    ExternalAdapterValidateParams, ExternalAdapterValidationResult,
};
#[allow(unused_imports)]
pub use conversation_cleanup::{
    ConversationCleanupDeleted, ConversationCleanupMode, ConversationCleanupPostCheck,
    ConversationCleanupReport, ConversationCleanupRequest, ConversationCleanupSkipped,
    ConversationCleanupTarget, CONVERSATION_CLEANUP_SCHEMA_VERSION,
};
#[allow(unused_imports)]
pub use conversation_cleanup_candidates::{
    ConversationCleanupCandidate, ConversationCleanupCandidateCategory,
    ConversationCleanupCandidateReport, ConversationCleanupCandidateSummary,
    ConversationCleanupCategoryCounts, CONVERSATION_CLEANUP_CANDIDATE_SCHEMA_VERSION,
    DEFAULT_LOW_VALUE_KEYWORDS, DEFAULT_LOW_VALUE_MAX_CHARS, DEFAULT_LOW_VALUE_MAX_TURNS,
    DEFAULT_STALE_GRACE_DAYS, FIRST_PROMPT_SUMMARY_CHARS,
};
#[allow(unused_imports)]
pub use conversation_merge::{ConversationDatabaseMergeReport, CONVERSATION_MERGE_SCHEMA_VERSION};
#[allow(unused_imports)]
pub use conversation_records::{resolve_time_window_bounds, resolve_unified_time};
#[allow(unused_imports)]
pub use runtime::ConversationsRuntime;
#[allow(unused_imports)]
pub use service::ConversationsService;

#[cfg(test)]
#[path = "conversation_state_revision_tests.rs"]
mod state_revision_tests;

#[cfg(test)]
#[path = "service_tests.rs"]
mod service_tests;
