use crate::conversations::{ConversationBlockDetail, ConversationSessionListItem};
use crate::memory::{
    GlobalMemoryWorkflowReport, MemoryMarkdownPipelineReport, MemoryPipelineParams,
    MemoryRebuildResult, MemoryRecallContentReference, MemoryRecallSearchParams,
    MemoryRecallSearchResult, MemoryRecallSession, MemoryRecallSessionCreateParams,
    MemoryRecallSessionGetParams, MemoryRecallSessionReference, MemoryRecallTurn,
    MemoryRecallTurnCancelParams, MemoryRecallTurnSendParams, MemoryScope,
    MemoryScopeRebuildParams, MemoryStorage, MemoryTaskGetParams, MemoryTaskListParams,
    MemoryTaskRetryParams, MemoryTaskView, RecentAndProjectWorkflowReport,
    SessionBranchWorkflowReport, UnprocessedSessionScanParams,
};
use crate::AppService;
use agent_contracts::AgentExecutionPort;
use agent_engine::domain::AgentId;
use asset_core::contracts::{AppError, AppResult};
use asset_core::tasks::TaskHandle;
use chrono::{DateTime, Utc};
use serde_json::Value;

impl AppService {
    pub async fn run_memory_full_pipeline(
        &self,
        port_override: Option<&dyn AgentExecutionPort>,
        storage_override: Option<&MemoryStorage>,
    ) -> AppResult<MemoryMarkdownPipelineReport> {
        self.memory
            .run_memory_full_pipeline(port_override, storage_override)
            .await
    }

    pub fn is_memory_pipeline_active(&self) -> bool {
        self.memory.is_memory_pipeline_active()
    }

    pub async fn start_memory_pipeline(
        &self,
        params: MemoryPipelineParams,
    ) -> AppResult<TaskHandle<Value>> {
        self.memory.start_memory_pipeline(params).await
    }

    pub async fn has_pending_memory_work(&self, now: DateTime<Utc>) -> AppResult<bool> {
        self.memory.has_pending_memory_work(now).await
    }

    pub async fn list_unprocessed_conversation_sessions(
        &self,
        params: UnprocessedSessionScanParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        self.memory
            .list_unprocessed_conversation_sessions(params)
            .await
    }

    pub async fn reproject_memory_views(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<RecentAndProjectWorkflowReport> {
        self.memory.reproject_memory_views(storage).await
    }

    pub async fn rebuild_memory_scope(
        &self,
        params: MemoryScopeRebuildParams,
    ) -> AppResult<MemoryRebuildResult> {
        self.memory.rebuild_memory_scope(params).await
    }

    pub async fn schedule_memory_recall_turn(&self, turn_id: &str) -> AppResult<()> {
        self.memory.schedule_memory_recall_turn(turn_id).await
    }

    pub async fn persist_recall_conversation(
        &self,
        session: &MemoryRecallSession,
        turns: &[MemoryRecallTurn],
    ) -> AppResult<()> {
        self.memory
            .persist_recall_conversation(session, turns)
            .await
    }

    pub async fn resolve_recall_assignment(&self) -> AppResult<(AgentId, Option<String>)> {
        let (instance_id, model) = self.memory.resolve_recall_assignment().await?;
        let agent_id = AgentId::parse(instance_id.as_str())
            .map_err(|error| AppError::Validation(error.to_string()))?;
        Ok((agent_id, model))
    }

    pub async fn load_memory_recall_block(
        &self,
        scope: &MemoryScope,
        reference: &MemoryRecallContentReference,
    ) -> AppResult<ConversationBlockDetail> {
        self.memory.load_memory_recall_block(scope, reference).await
    }

    pub async fn create_memory_recall_session(
        &self,
        params: MemoryRecallSessionCreateParams,
    ) -> AppResult<MemoryRecallSession> {
        self.memory.create_memory_recall_session(params).await
    }

    pub async fn get_memory_recall_session(
        &self,
        params: MemoryRecallSessionGetParams,
    ) -> AppResult<MemoryRecallSession> {
        self.memory.get_memory_recall_session(params).await
    }

    pub async fn send_memory_recall_turn(
        &self,
        params: MemoryRecallTurnSendParams,
    ) -> AppResult<MemoryRecallSession> {
        self.memory.send_memory_recall_turn(params).await
    }

    pub async fn cancel_memory_recall_turn(
        &self,
        params: MemoryRecallTurnCancelParams,
    ) -> AppResult<MemoryRecallSession> {
        self.memory.cancel_memory_recall_turn(params).await
    }

    pub async fn recover_memory_recall_turns(&self) -> AppResult<usize> {
        self.memory.recover_memory_recall_turns().await
    }

    pub async fn recall_session_reference_exists_for_scope(
        &self,
        scope: &MemoryScope,
        reference: &MemoryRecallSessionReference,
    ) -> AppResult<bool> {
        self.memory
            .recall_session_reference_exists_for_scope(scope, reference)
            .await
    }

    pub async fn recall_content_reference_exists_for_scope(
        &self,
        scope: &MemoryScope,
        reference: &MemoryRecallContentReference,
    ) -> AppResult<bool> {
        self.memory
            .recall_content_reference_exists_for_scope(scope, reference)
            .await
    }

    pub async fn search_memory_recall(
        &self,
        params: MemoryRecallSearchParams,
    ) -> AppResult<MemoryRecallSearchResult> {
        self.memory.search_memory_recall(params).await
    }

    pub fn list_memory_task_views(
        &self,
        params: MemoryTaskListParams,
    ) -> AppResult<Vec<MemoryTaskView>> {
        self.memory.list_memory_task_views(params)
    }

    pub fn get_memory_task_view(
        &self,
        params: MemoryTaskGetParams,
    ) -> AppResult<Option<MemoryTaskView>> {
        self.memory.get_memory_task_view(params)
    }

    pub fn cancel_memory_task_view(
        &self,
        params: MemoryTaskGetParams,
    ) -> AppResult<MemoryTaskView> {
        self.memory.cancel_memory_task_view(params)
    }

    pub async fn retry_memory_task(
        &self,
        params: MemoryTaskRetryParams,
    ) -> AppResult<MemoryTaskView> {
        self.memory.retry_memory_task(params).await
    }

    pub async fn wait_for_memory_task(&self, task_id: &str) -> AppResult<Option<MemoryTaskView>> {
        self.memory.wait_for_memory_task(task_id).await
    }

    pub async fn run_global_memory_workflow(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<GlobalMemoryWorkflowReport> {
        self.memory.run_global_memory_workflow(storage).await
    }

    pub async fn run_recent_and_project_workflow(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<RecentAndProjectWorkflowReport> {
        self.memory.run_recent_and_project_workflow(storage).await
    }

    pub async fn run_recent_and_project_workflow_at(
        &self,
        storage: &MemoryStorage,
        now: DateTime<Utc>,
    ) -> AppResult<RecentAndProjectWorkflowReport> {
        self.memory
            .run_recent_and_project_workflow_at(storage, now)
            .await
    }

    pub async fn run_session_branch_workflow(
        &self,
        port_override: Option<&dyn AgentExecutionPort>,
        storage_override: Option<&MemoryStorage>,
    ) -> AppResult<SessionBranchWorkflowReport> {
        self.memory
            .run_session_branch_workflow(port_override, storage_override)
            .await
    }

    pub async fn run_session_branch_workflow_at(
        &self,
        port_override: Option<&dyn AgentExecutionPort>,
        storage_override: Option<&MemoryStorage>,
        now: DateTime<Utc>,
    ) -> AppResult<SessionBranchWorkflowReport> {
        self.memory
            .run_session_branch_workflow_at(port_override, storage_override, now)
            .await
    }
}
