#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Memory vertical slice (ADR-0029 / T12).
//!
//! Default-private capability modules (`model`, `storage`, `recent`, `recall`,
//! `workflows`) with curated re-exports only; no root-level wildcard re-export is allowed. The
//! three `memory_*` SQL tables are owned here, and Markdown-first storage under
//! the memory root stays byte-compatible with the pre-extraction layout.

mod event_handlers;
mod model;
mod params;
mod public;
mod recall;
mod recent;
mod runtime;
mod service;
mod storage;
mod tasks;
mod types;
mod workflows;

#[cfg(test)]
mod test_support;

pub use model::{
    compute_global_consolidation_fingerprint, compute_project_consolidation_fingerprint,
    is_node_ablated, is_worktree_like_path, legacy_project_slug_prefix, lookup_watermark_in_index,
    normalize_legacy_recall_block_id, normalize_legacy_recall_turn_id, project_path_to_slug,
    redact_memory_text, remove_session_watermark_keys, resolve_canonical_project_path,
    resolve_canonical_project_slug, BatchMemoryCommitItem, BatchMemoryCommitOutcome,
    BatchMemoryCommitPlan, BoundedMemoryBudgetPolicy, CandidateSession, CandidateSessionCoverage,
    CandidateSessionSummary, ContinuableMemoryItemView, GlobalConsolidationInput,
    GlobalConsolidationOperation, GlobalConsolidationResult, GlobalMemory, GlobalMemoryJob,
    GlobalMemoryJobStatus, GlobalMemorySource, GlobalMemoryVersion, GlobalMemoryVersionStatus,
    L2CandidateReferenceView, L2MemoryItemView, L2ProjectMemoryView, L2PromotionCandidate,
    L2SourceAvailabilityItem, L2SourceReferenceView, L2SupersededIndexItem,
    L3CandidateReferenceView, L3GlobalMemoryView, L3MemoryItemView, L3PromotionCandidate,
    L3SourceReferenceView, L3SupersededIndexItem, LastSyncNodeAction, LastSyncNodeEntry,
    LastSyncReceipt, MemoryCommitResult, MemoryExecutionWorkOrder, MemoryGenerationCoverage,
    MemoryGenerationItem, MemoryGenerationProject, MemoryGenerationResult, MemoryItemCategory,
    MemoryItemStatus, MemoryJobPurpose, MemoryMaintenanceWorkOrderPayload, MemoryNodeKind,
    MemoryNodeStatusPatch, MemoryNodeTodo, MemoryProjectStateView, MemoryPromotionNomination,
    MemoryRecallContentReference, MemoryRecallSearchHit, MemoryRecallSearchResult,
    MemoryRecallSession, MemoryRecallSessionReference, MemoryRecallSessionStatus,
    MemoryRecallStructuredOutput, MemoryRecallTurn, MemoryRecallTurnRef, MemoryRecallTurnStatus,
    MemoryRecipe, MemoryRecipeSnapshot, MemoryRecordKind, MemoryRedactionResult, MemoryScope,
    MemoryTreeNode, MemoryWindow, MemoryWorkOrder, MemoryWorkOrderScope, NodeStatus,
    ProjectConsolidationInput, ProjectConsolidationOperation, ProjectConsolidationResult,
    ProjectMemory, ProjectMemoryJob, ProjectMemoryJobStatus, ProjectMemorySource,
    ProjectMemoryState, ProjectMemoryVersion, ProjectMemoryVersionStatus, QuarantineReason,
    RecentMemoryErrorView, RecentMemoryEvent, RecentMemoryEventCategory, RecentMemoryEventTarget,
    RecentMemoryItemView, RecentMemorySnapshotView, RecentMemoryState, RecentMemoryStateView,
    RecentMemoryStatus, RecentNodeStatus, RecentNodeTodoView, RecentProjectView,
    RecentSessionReferenceView, RecentSnapshotPublicationKind, RecentSnapshotSessionEvidence,
    RecentSnapshotWorkOrderEvidencePack, RecentSnapshotWorkOrderPayload, RecentStateFile,
    RecentStateProject, RecentTopicView, RecentTreeNodeView, ResolvedEvidenceRef,
    SessionCoverageProjection, SessionCoverageState, SessionJobEvaluationContext, SessionMemory,
    SessionMemoryJob, SessionMemoryJobStatus, SessionMemorySourceReference, SessionMemoryStatus,
    SessionWatermarkRecord, SkippedSessionWatermark, SourceAvailability, TodoVerdict,
    TopicEvolutionCommitPayload, TopicTree, WatermarksLedger, WorktreeFolder,
    ALLOWED_MEMORY_GENERATION_TOOLS, DEFAULT_BUDGET_POLICY_V1, DEFAULT_BUDGET_POLICY_VERSION,
    DEFAULT_MEMORY_CONTRACT_VERSION, DEFAULT_PROJECTION_POLICY, DEFAULT_PROJECTION_POLICY_VERSION,
    DEFAULT_SNAPSHOT_MEMORY_CONTRACT,
};

pub use asset_core::contracts::MemorySkillBinding;

pub use storage::{
    project_state_to_markdown, rank_documents, recent_state_to_markdown, sync_project_markdown,
    MemoryStorage, SemanticDocument, SemanticMatch,
};

pub use event_handlers::SessionMemoryConsumer;
pub use params::{
    MemoryBacklogParams, MemoryContextResolveParams, MemoryNodeStatusUpdateParams,
    MemoryPipelineParams, MemoryProjectGetParams, MemoryProjectStateGetParams, MemoryRebuildReason,
    MemoryRebuildTarget, MemoryRecallSearchParams, MemoryRecallSessionCreateParams,
    MemoryRecallSessionGetParams, MemoryRecallTurnCancelParams, MemoryRecallTurnSendParams,
    MemoryRecentQueryParams, MemoryRecentRefreshParams, MemoryReferenceRepairParams,
    MemoryScopeRebuildParams, MemorySessionRetryParams, MemoryTaskGetParams, MemoryTaskListParams,
    MemoryTaskRetryParams,
};
pub use recall::memory_recall_prompt::build_recall_prompt;
pub use recall::memory_recall_query_repo::{
    filter_valid_recall_sessions_sqlx, list_memory_recall_turn_refs_sqlx,
    load_recall_parts_for_turns_sqlx, RecallPartFacts,
};
pub use recall::memory_recall_workflow::{
    MAX_RECALL_ANSWER_CHARS, MAX_RECALL_QUERY_CHARS, MAX_RECALL_REFERENCES, RECALL_ADAPTER_ID,
    RECALL_SOURCE_ID,
};
pub use recent::recent_snapshot::{
    convert_recent_memory_state_to_file, convert_recent_state_file_to_view,
};
pub use recent::{
    is_internal_memory_or_runtime_path, MemoryBacklogProjectSummary, MemoryBacklogSessionPreview,
    MemoryCognitionBacklogView, RecentConversationSession, RecentConversationSessionListParams,
    RecentConversationView, UnprocessedMemoryCandidate, UnprocessedSessionScanParams,
};
pub use runtime::MemoryRuntime;
pub use service::{MemoryConversationQueryPort, MemoryReferenceStore, MemoryService};
pub use storage::legacy_archive::archive_legacy_memory_once;
pub use storage::memory_markdown_views::MemoryMarkdownFileView;
pub use tasks::memory_task_view;
pub use types::{
    MemoryContextReference, MemoryContextResult, MemoryProjectView, MemoryRebuildResult,
    MemoryTaskView,
};
pub use workflows::activity_watchdog::{
    run_with_activity_watchdog, ActivityWatchdogConfig, WatchdogTimeoutKind,
};
pub use workflows::global_memory_context::{
    bullet_lines, context_revision, estimate_context_tokens, fit_context_section, session_short_id,
};
pub use workflows::memory_rebuild::MemoryReprojectReport;
