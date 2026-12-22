pub mod activity_watchdog;
pub mod event_handlers;
pub mod global_memory_context;
pub mod legacy_archive;
pub mod memory_agent_session;
pub mod memory_markdown_pipeline;
pub mod memory_markdown_views;
pub mod memory_pipeline;
pub mod memory_pipeline_query;
pub mod memory_public;
pub mod memory_rebuild;
pub mod memory_recall_executor;
pub mod memory_recall_prompt;
pub mod memory_recall_query_repo;
pub mod memory_recall_workflow;
pub mod memory_search;
pub mod memory_search_matching;
pub mod memory_tasks;
pub mod memory_workflow_global;
pub mod memory_workflow_recent_project;
pub mod params;
mod prelude;
pub mod reasoning_loop;
pub mod recent;
pub mod runtime;
#[allow(clippy::module_inception)]
pub mod service;
pub mod session_branch_workflow;
pub mod session_coordinator;
pub mod state_loader;
pub mod state_service;
pub mod types;

pub use event_handlers::SessionMemoryConsumer;
pub use reasoning_loop::{
    execute_inspect_commit_loop, parse_agent_decision, unpeel_json, MemoryAgentDecision,
    MemoryCommitDecision, MemoryInspectDecision, SimplifiedBranchItem,
};
pub use service::{MemoryConversationQueryPort, MemoryReferenceStore, MemoryService};

pub use memory_markdown_pipeline::MemoryMarkdownPipelineReport;
pub use memory_markdown_views::MemoryMarkdownFileView;
pub use memory_workflow_global::GlobalMemoryWorkflowReport;
pub use memory_workflow_recent_project::{
    legacy_project_slug_prefix, parse_session_markdown, project_path_to_slug,
    ParsedSessionMarkdown, RecentAndProjectWorkflowReport,
};
pub use session_branch_workflow::{
    BranchItem, ExtractedSessionBranches, SessionBranchExtractorAgent, SessionBranchWorkflowReport,
};

pub use activity_watchdog::{
    run_with_activity_watchdog, ActivityWatchdogConfig, WatchdogTimeoutKind,
};
pub use global_memory_context::{
    bullet_lines, context_revision, estimate_context_tokens, fit_context_section, session_short_id,
};
pub use legacy_archive::archive_legacy_memory_once;
pub use memory_agent_session::{
    ActiveMemoryAgentSession, MemoryAgentSessionParams, MemoryTurnProgressSink,
};
pub use memory_pipeline::MemoryPipelineParams;
pub use memory_pipeline_query::UnprocessedSessionScanParams;
pub use memory_recall_query_repo::{
    filter_valid_recall_sessions_sqlx, list_memory_recall_turn_refs_sqlx,
    load_recall_parts_for_turns_sqlx, RecallPartFacts,
};
pub use memory_recall_workflow::{
    MAX_RECALL_ANSWER_CHARS, MAX_RECALL_QUERY_CHARS, MAX_RECALL_REFERENCES, RECALL_ADAPTER_ID,
    RECALL_SOURCE_ID,
};
pub use params::*;
pub use recent::recent_snapshot::{
    convert_recent_memory_state_to_file, convert_recent_state_file_to_view,
};
pub use recent::{
    RecentConversationSession, RecentConversationSessionListParams, RecentConversationView,
};
pub use runtime::MemoryRuntime;
pub use session_coordinator::start_session_memory_coordinator;
pub use types::{
    MemoryContextReference, MemoryContextResult, MemoryProjectView, MemoryRebuildResult,
    MemoryTaskView,
};
