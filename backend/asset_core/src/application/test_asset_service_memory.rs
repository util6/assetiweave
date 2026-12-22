//! Minimal in-crate stand-in for `asset_service::memory` so the `asset_core`
//! test shim compiles without pulling `conversations` into `asset_core`.
#![allow(dead_code, unused_variables)]
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::backend::application::memory::generation_skill::GenerationSkillLibraryPort;
use crate::backend::application::{AppError, AppResult};
use crate::backend::domain::agents::AgentId;
use crate::backend::domain::system::ports::{MemoryReferencePort, SourceRootLookupPort};
use crate::backend::domain::AppErrorView;
use crate::backend::infrastructure::runtime::{AgentsRuntime, KernelRuntime};
use crate::backend::infrastructure::tasks::TaskHandle;
use agent_contracts::AgentExecutionPort;
use chrono::{DateTime, Utc};
use serde_json::Value;

use super::conversations_stub::{
    ConversationBlockDetail, ConversationSessionListItem, ConversationsService,
};

fn unsupported<T>() -> AppResult<T> {
    Err(AppError::Validation(
        "memory slice is not wired inside asset_core test shim".to_string(),
    ))
}

/// Minimal in-crate stand-in for the memory slice's Markdown storage handle.
#[derive(Clone, Debug, Default)]
pub struct MemoryStorage;

impl MemoryStorage {
    pub fn new_with_root(_root: std::path::PathBuf) -> Self {
        Self
    }
}

/// In-crate stand-in for the memory slice runtime container. Mirrors the real
/// coordinator handle lifecycle so asset_core's shutdown-deadline test keeps
/// exercising bounded-wait behavior through the shim.
pub struct MemoryRuntime {
    session_coordinator: std::sync::Mutex<
        Option<(
            tokio_util::sync::CancellationToken,
            tokio::task::JoinHandle<()>,
        )>,
    >,
    coordinator_timed_out: std::sync::atomic::AtomicBool,
}

impl MemoryRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            session_coordinator: std::sync::Mutex::new(None),
            coordinator_timed_out: std::sync::atomic::AtomicBool::new(false),
        })
    }

    pub async fn stop_session_coordinator_until(&self, deadline: tokio::time::Instant) -> bool {
        let handle = self
            .session_coordinator
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some((cancellation, mut join)) = handle {
            cancellation.cancel();
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remaining, &mut join).await {
                Ok(_) => true,
                Err(_) => {
                    join.abort();
                    false
                }
            }
        } else {
            true
        }
    }

    pub fn mark_coordinator_timed_out(&self) {
        self.coordinator_timed_out
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn coordinator_timed_out(&self) -> bool {
        self.coordinator_timed_out
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub fn register_session_coordinator(
        &self,
        cancellation: tokio_util::sync::CancellationToken,
        join: tokio::task::JoinHandle<()>,
    ) {
        if let Ok(mut slot) = self.session_coordinator.lock() {
            *slot = Some((cancellation, join));
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RecentConversationSession;
#[derive(Clone, Debug, Default)]
pub struct RecentConversationSessionListParams;
#[derive(Clone, Debug, Default)]
pub struct RecentConversationView;

pub fn start_session_memory_coordinator(_service: MemoryService) {}

macro_rules! stub_types {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Clone, Debug, Default)]
            pub struct $name;
        )*
    };
}

stub_types!(
    GlobalMemoryWorkflowReport,
    LastSyncReceipt,
    MemoryCommitResult,
    MemoryContextResolveParams,
    MemoryContextResult,
    MemoryMarkdownFileView,
    MemoryMarkdownPipelineReport,
    MemoryNodeStatusUpdateParams,
    MemoryPipelineParams,
    MemoryProjectGetParams,
    MemoryProjectStateView,
    MemoryProjectView,
    MemoryRebuildResult,
    MemoryRecallContentReference,
    MemoryRecallSearchParams,
    MemoryRecallSearchResult,
    MemoryRecallSession,
    MemoryRecallSessionCreateParams,
    MemoryRecallSessionGetParams,
    MemoryRecallSessionReference,
    MemoryRecallTurn,
    MemoryRecallTurnCancelParams,
    MemoryRecallTurnSendParams,
    MemoryRecentQueryParams,
    MemoryRecentRefreshParams,
    MemoryScope,
    MemoryScopeRebuildParams,
    MemoryTaskGetParams,
    MemoryTaskListParams,
    MemoryTaskView,
    MemoryTreeNode,
    NodeStatus,
    ProjectMemoryState,
    RecentAndProjectWorkflowReport,
    RecentMemoryEventTarget,
    RecentMemoryState,
    RecentMemoryStateView,
    SessionBranchWorkflowReport,
    TopicEvolutionCommitPayload,
    UnprocessedSessionScanParams,
);

/// Minimal in-crate stand-in for the memory projection's L2 view DTO.
#[derive(Clone, Debug, Default)]
pub struct L2ProjectMemoryView;

#[derive(Clone, Debug, Default)]
pub struct MemoryTaskRetryParams {
    pub task_id: String,
}

pub use crate::backend::domain::MemorySkillBinding;

#[derive(Clone)]
pub struct MemoryReferenceStore;

impl MemoryReferenceStore {
    pub fn new(_kernel: Arc<KernelRuntime>) -> Self {
        Self
    }
}

#[async_trait::async_trait]
impl MemoryReferencePort for MemoryReferenceStore {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        Ok(HashSet::new())
    }
}

#[derive(Clone)]
pub struct MemoryService {
    kernel: Arc<KernelRuntime>,
}

impl MemoryService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        _memory: Arc<MemoryRuntime>,
        _agents: Arc<AgentsRuntime>,
        _source_roots: Arc<dyn SourceRootLookupPort>,
        _generation_skills: Arc<dyn GenerationSkillLibraryPort>,
        _conversations: Arc<ConversationsService>,
    ) -> Self {
        Self { kernel }
    }

    pub fn memory_storage(&self) -> MemoryStorage {
        MemoryStorage::new_with_root(self.kernel.config().memory_root.clone())
    }

    pub async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        Ok(HashSet::new())
    }
    pub async fn validate_memory_settings(&self, _v: &Value) -> AppResult<()> {
        Ok(())
    }
    pub async fn resolve_memory_context(
        &self,
        _p: MemoryContextResolveParams,
    ) -> AppResult<MemoryContextResult> {
        unsupported()
    }
    pub async fn resolve_context_project_path(
        &self,
        _p: Option<&str>,
    ) -> AppResult<Option<String>> {
        unsupported()
    }
    pub async fn get_recent_memory_markdown_view(
        &self,
        _d: Option<&str>,
    ) -> AppResult<MemoryMarkdownFileView> {
        unsupported()
    }
    pub async fn get_project_memory_markdown_view(
        &self,
        _p: &str,
    ) -> AppResult<MemoryMarkdownFileView> {
        unsupported()
    }
    pub async fn get_memory_project(
        &self,
        _p: MemoryProjectGetParams,
    ) -> AppResult<Option<MemoryProjectView>> {
        unsupported()
    }
    pub async fn get_project_memory_l2(&self, _p: &str) -> AppResult<Option<L2ProjectMemoryView>> {
        unsupported()
    }
    pub async fn get_recent_memory_event_target(
        &self,
        _e: String,
    ) -> AppResult<Option<RecentMemoryEventTarget>> {
        unsupported()
    }
    pub async fn list_recent_conversation_sessions(
        &self,
        _p: RecentConversationSessionListParams,
    ) -> AppResult<Vec<RecentConversationSession>> {
        unsupported()
    }
    pub async fn list_recent_conversation_sessions_at(
        &self,
        _p: RecentConversationSessionListParams,
        _n: DateTime<Utc>,
    ) -> AppResult<Vec<RecentConversationSession>> {
        unsupported()
    }
    pub async fn get_recent_memory_snapshot(&self) -> AppResult<RecentMemoryStateView> {
        unsupported()
    }
    pub async fn get_recent_memory_snapshot_with_storage(
        &self,
        _s: &MemoryStorage,
    ) -> AppResult<RecentMemoryStateView> {
        unsupported()
    }
    pub async fn query_recent_memory_state(
        &self,
        _p: MemoryRecentQueryParams,
    ) -> AppResult<RecentMemoryState> {
        unsupported()
    }
    pub async fn query_recent_memory_snapshot(
        &self,
        _p: MemoryRecentQueryParams,
    ) -> AppResult<RecentMemoryStateView> {
        unsupported()
    }
    pub async fn query_recent_memory_snapshot_with_storage(
        &self,
        _p: MemoryRecentQueryParams,
        _s: &MemoryStorage,
    ) -> AppResult<RecentMemoryStateView> {
        unsupported()
    }
    pub async fn query_recent_memory_markdown_and_snapshot(
        &self,
        _p: MemoryRecentQueryParams,
    ) -> AppResult<(RecentMemoryStateView, String)> {
        unsupported()
    }
    pub async fn query_recent_memory_markdown_and_snapshot_with_storage(
        &self,
        _p: MemoryRecentQueryParams,
        _s: &MemoryStorage,
    ) -> AppResult<(RecentMemoryStateView, String)> {
        unsupported()
    }
    pub async fn get_memory_project_state_view(
        &self,
        _p: &str,
    ) -> AppResult<Option<MemoryProjectStateView>> {
        unsupported()
    }
    pub async fn get_memory_project_state_view_with_storage(
        &self,
        _p: &str,
        _s: &MemoryStorage,
    ) -> AppResult<Option<MemoryProjectStateView>> {
        unsupported()
    }
    pub async fn update_memory_node_status_for_ui(
        &self,
        _p: MemoryNodeStatusUpdateParams,
    ) -> AppResult<MemoryTreeNode> {
        unsupported()
    }
    pub async fn refresh_memory_recent_state_view(
        &self,
        _p: MemoryRecentRefreshParams,
    ) -> AppResult<RecentMemoryStateView> {
        unsupported()
    }
    pub async fn commit_memory_topic_evolution_to(
        &self,
        _p: TopicEvolutionCommitPayload,
        _s: &MemoryStorage,
    ) -> AppResult<MemoryCommitResult> {
        unsupported()
    }
    pub async fn commit_memory_topic_evolution_with_scanned_to_turn_to(
        &self,
        _p: TopicEvolutionCommitPayload,
        _t: Option<u32>,
        _s: &MemoryStorage,
    ) -> AppResult<MemoryCommitResult> {
        unsupported()
    }
    pub async fn commit_memory_topic_evolution(
        &self,
        _p: TopicEvolutionCommitPayload,
    ) -> AppResult<MemoryCommitResult> {
        unsupported()
    }
    pub async fn commit_memory_topic_evolution_with_scanned_to_turn(
        &self,
        _p: TopicEvolutionCommitPayload,
        _t: Option<u32>,
    ) -> AppResult<MemoryCommitResult> {
        unsupported()
    }
    pub async fn update_memory_node_status_in(
        &self,
        _id: &str,
        _st: NodeStatus,
        _ps: Option<&str>,
        _w: Option<&str>,
        _s: &MemoryStorage,
    ) -> AppResult<MemoryTreeNode> {
        unsupported()
    }
    pub async fn update_memory_node_status(
        &self,
        _id: &str,
        _st: NodeStatus,
        _ps: Option<&str>,
        _w: Option<&str>,
    ) -> AppResult<MemoryTreeNode> {
        unsupported()
    }
    pub async fn advance_memory_session_watermark_in(
        &self,
        _ps: &str,
        _sid: &str,
        _t: u32,
        _s: &MemoryStorage,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn advance_memory_session_watermark(
        &self,
        _ps: &str,
        _sid: &str,
        _t: u32,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn check_memory_session_watermark_in(
        &self,
        _ps: &str,
        _sid: &str,
        _s: &MemoryStorage,
    ) -> AppResult<Option<u32>> {
        unsupported()
    }
    pub async fn check_memory_session_watermark(
        &self,
        _ps: &str,
        _sid: &str,
    ) -> AppResult<Option<u32>> {
        unsupported()
    }
    pub async fn reset_memory_watermarks_in(
        &self,
        _ps: Option<&str>,
        _s: &MemoryStorage,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn reset_memory_watermarks(&self, _ps: Option<&str>) -> AppResult<()> {
        unsupported()
    }
    pub async fn get_project_memory_state_in(
        &self,
        _ps: &str,
        _s: &MemoryStorage,
    ) -> AppResult<Option<ProjectMemoryState>> {
        unsupported()
    }
    pub async fn get_project_memory_state(
        &self,
        _ps: &str,
    ) -> AppResult<Option<ProjectMemoryState>> {
        unsupported()
    }
    pub async fn memory_session_watermark_index(&self) -> AppResult<HashMap<String, u32>> {
        unsupported()
    }
    pub async fn memory_session_watermark_index_in(
        &self,
        _s: &MemoryStorage,
    ) -> AppResult<HashMap<String, u32>> {
        unsupported()
    }
    pub async fn memory_session_reference_index(&self) -> AppResult<HashSet<String>> {
        unsupported()
    }
    pub async fn memory_session_reference_index_in(
        &self,
        _s: &MemoryStorage,
    ) -> AppResult<HashSet<String>> {
        unsupported()
    }
    pub async fn record_memory_last_sync_in(
        &self,
        _r: &LastSyncReceipt,
        _s: &MemoryStorage,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn record_memory_last_sync(&self, _r: &LastSyncReceipt) -> AppResult<()> {
        unsupported()
    }
    pub async fn get_memory_last_sync(&self) -> AppResult<Option<LastSyncReceipt>> {
        unsupported()
    }
    pub async fn run_memory_full_pipeline(
        &self,
        _p: Option<&dyn AgentExecutionPort>,
        _s: Option<&MemoryStorage>,
    ) -> AppResult<MemoryMarkdownPipelineReport> {
        unsupported()
    }
    pub fn is_memory_pipeline_active(&self) -> bool {
        false
    }
    pub async fn start_memory_pipeline(
        &self,
        _p: MemoryPipelineParams,
    ) -> AppResult<TaskHandle<Value>> {
        unsupported()
    }
    pub async fn has_pending_memory_work(&self, _n: DateTime<Utc>) -> AppResult<bool> {
        unsupported()
    }
    pub async fn list_unprocessed_conversation_sessions(
        &self,
        _p: UnprocessedSessionScanParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        unsupported()
    }
    pub async fn reproject_memory_views(
        &self,
        _s: &MemoryStorage,
    ) -> AppResult<RecentAndProjectWorkflowReport> {
        unsupported()
    }
    pub async fn rebuild_memory_scope(
        &self,
        _p: MemoryScopeRebuildParams,
    ) -> AppResult<MemoryRebuildResult> {
        unsupported()
    }
    pub async fn schedule_memory_recall_turn(&self, _id: &str) -> AppResult<()> {
        unsupported()
    }
    pub async fn persist_recall_conversation(
        &self,
        _s: &MemoryRecallSession,
        _t: &[MemoryRecallTurn],
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn resolve_recall_assignment(&self) -> AppResult<(AgentId, Option<String>)> {
        unsupported()
    }
    pub async fn load_memory_recall_block(
        &self,
        _sc: &MemoryScope,
        _r: &MemoryRecallContentReference,
    ) -> AppResult<ConversationBlockDetail> {
        unsupported()
    }
    pub async fn create_memory_recall_session(
        &self,
        _p: MemoryRecallSessionCreateParams,
    ) -> AppResult<MemoryRecallSession> {
        unsupported()
    }
    pub async fn get_memory_recall_session(
        &self,
        _p: MemoryRecallSessionGetParams,
    ) -> AppResult<MemoryRecallSession> {
        unsupported()
    }
    pub async fn send_memory_recall_turn(
        &self,
        _p: MemoryRecallTurnSendParams,
    ) -> AppResult<MemoryRecallSession> {
        unsupported()
    }
    pub async fn cancel_memory_recall_turn(
        &self,
        _p: MemoryRecallTurnCancelParams,
    ) -> AppResult<MemoryRecallSession> {
        unsupported()
    }
    pub async fn recover_memory_recall_turns(&self) -> AppResult<usize> {
        unsupported()
    }
    pub async fn recall_session_reference_exists_for_scope(
        &self,
        _sc: &MemoryScope,
        _r: &MemoryRecallSessionReference,
    ) -> AppResult<bool> {
        unsupported()
    }
    pub async fn recall_content_reference_exists_for_scope(
        &self,
        _sc: &MemoryScope,
        _r: &MemoryRecallContentReference,
    ) -> AppResult<bool> {
        unsupported()
    }
    pub async fn search_memory_recall(
        &self,
        _p: MemoryRecallSearchParams,
    ) -> AppResult<MemoryRecallSearchResult> {
        unsupported()
    }
    pub fn list_memory_task_views(
        &self,
        _p: MemoryTaskListParams,
    ) -> AppResult<Vec<MemoryTaskView>> {
        unsupported()
    }
    pub fn get_memory_task_view(
        &self,
        _p: MemoryTaskGetParams,
    ) -> AppResult<Option<MemoryTaskView>> {
        unsupported()
    }
    pub fn cancel_memory_task_view(&self, _p: MemoryTaskGetParams) -> AppResult<MemoryTaskView> {
        unsupported()
    }
    pub async fn retry_memory_task(&self, _p: MemoryTaskRetryParams) -> AppResult<MemoryTaskView> {
        unsupported()
    }
    pub async fn wait_for_memory_task(&self, _id: &str) -> AppResult<Option<MemoryTaskView>> {
        unsupported()
    }
    pub async fn run_global_memory_workflow(
        &self,
        _s: &MemoryStorage,
    ) -> AppResult<GlobalMemoryWorkflowReport> {
        unsupported()
    }
    pub async fn run_recent_and_project_workflow(
        &self,
        _s: &MemoryStorage,
    ) -> AppResult<RecentAndProjectWorkflowReport> {
        unsupported()
    }
    pub async fn run_recent_and_project_workflow_at(
        &self,
        _s: &MemoryStorage,
        _n: DateTime<Utc>,
    ) -> AppResult<RecentAndProjectWorkflowReport> {
        unsupported()
    }
    pub async fn run_session_branch_workflow(
        &self,
        _p: Option<&dyn AgentExecutionPort>,
        _s: Option<&MemoryStorage>,
    ) -> AppResult<SessionBranchWorkflowReport> {
        unsupported()
    }
    pub async fn run_session_branch_workflow_at(
        &self,
        _p: Option<&dyn AgentExecutionPort>,
        _s: Option<&MemoryStorage>,
        _n: DateTime<Utc>,
    ) -> AppResult<SessionBranchWorkflowReport> {
        unsupported()
    }
}
