use crate::memory::recent::recent::{
    RecentConversationSession, RecentConversationSessionListParams,
};
use crate::memory::{
    MemoryContextResolveParams, MemoryContextResult, MemoryMarkdownFileView,
    MemoryNodeStatusUpdateParams, MemoryProjectGetParams, MemoryProjectView,
    MemoryRecentQueryParams, MemoryRecentRefreshParams,
};
use crate::skills::{Asset, CatalogAsset};
use crate::AppService;
use asset_core::application::prelude::*;
use asset_core::application::AppResult;
use asset_core::domain::memory::{
    LastSyncReceipt, MemoryCommitResult, MemoryProjectStateView, MemorySkillBinding,
    MemoryTreeNode, NodeStatus, ProjectMemoryState, RecentMemoryEventTarget, RecentMemoryState,
    RecentMemoryStateView, TopicEvolutionCommitPayload,
};
use asset_core::domain::system::ports::MemoryReferencePort;
use asset_core::domain::{AppErrorView, L2ProjectMemoryView};
use asset_core::infrastructure::memory::storage::MemoryStorage;
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};

#[async_trait::async_trait]
impl MemoryReferencePort for AppService {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView> {
        self.memory.referenced_session_ids().await
    }
}

impl AppService {
    pub async fn load_active_generation_skill_text(&self) -> AppResult<String> {
        self.skills.load_active_generation_skill_text().await
    }

    pub async fn validate_generation_skill_asset(&self, asset_id: &str) -> AppResult<Asset> {
        self.skills.validate_generation_skill_asset(asset_id).await
    }

    pub async fn get_active_generation_skill_binding(&self) -> AppResult<MemorySkillBinding> {
        self.skills.get_active_generation_skill_binding().await
    }

    pub async fn duplicate_generation_skill_to_library(&self) -> AppResult<CatalogAsset> {
        self.skills.duplicate_generation_skill_to_library().await
    }

    pub async fn reset_generation_skill_to_default(&self) -> AppResult<()> {
        self.skills.reset_generation_skill_to_default().await
    }

    pub async fn validate_memory_settings(&self, settings_val: &Value) -> AppResult<()> {
        self.memory.validate_memory_settings(settings_val).await
    }

    pub async fn resolve_memory_context(
        &self,
        params: MemoryContextResolveParams,
    ) -> AppResult<MemoryContextResult> {
        self.memory.resolve_memory_context(params).await
    }

    pub async fn resolve_context_project_path(
        &self,
        raw_path: Option<&str>,
    ) -> AppResult<Option<String>> {
        self.memory.resolve_context_project_path(raw_path).await
    }

    pub async fn get_recent_memory_markdown_view(
        &self,
        date: Option<&str>,
    ) -> AppResult<MemoryMarkdownFileView> {
        self.memory.get_recent_memory_markdown_view(date).await
    }

    pub async fn get_project_memory_markdown_view(
        &self,
        project_path: &str,
    ) -> AppResult<MemoryMarkdownFileView> {
        self.memory
            .get_project_memory_markdown_view(project_path)
            .await
    }

    pub async fn get_memory_project(
        &self,
        params: MemoryProjectGetParams,
    ) -> AppResult<Option<MemoryProjectView>> {
        self.memory.get_memory_project(params).await
    }

    pub async fn get_project_memory_l2(
        &self,
        project_path: &str,
    ) -> AppResult<Option<L2ProjectMemoryView>> {
        self.memory.get_project_memory_l2(project_path).await
    }

    pub async fn get_recent_memory_event_target(
        &self,
        event_id: String,
    ) -> AppResult<Option<RecentMemoryEventTarget>> {
        self.memory.get_recent_memory_event_target(event_id).await
    }

    pub async fn list_recent_conversation_sessions(
        &self,
        params: RecentConversationSessionListParams,
    ) -> AppResult<Vec<RecentConversationSession>> {
        self.memory.list_recent_conversation_sessions(params).await
    }

    pub async fn list_recent_conversation_sessions_at(
        &self,
        params: RecentConversationSessionListParams,
        now: DateTime<Utc>,
    ) -> AppResult<Vec<RecentConversationSession>> {
        self.memory
            .list_recent_conversation_sessions_at(params, now)
            .await
    }

    pub async fn get_recent_memory_snapshot(&self) -> AppResult<RecentMemoryStateView> {
        self.memory.get_recent_memory_snapshot().await
    }

    #[cfg(test)]
    pub async fn get_recent_memory_snapshot_with_storage(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<RecentMemoryStateView> {
        self.memory
            .get_recent_memory_snapshot_with_storage(storage)
            .await
    }

    pub async fn query_recent_memory_state(
        &self,
        params: MemoryRecentQueryParams,
    ) -> AppResult<RecentMemoryState> {
        self.memory.query_recent_memory_state(params).await
    }

    pub async fn query_recent_memory_snapshot(
        &self,
        params: MemoryRecentQueryParams,
    ) -> AppResult<RecentMemoryStateView> {
        self.memory.query_recent_memory_snapshot(params).await
    }

    #[cfg(test)]
    pub async fn query_recent_memory_snapshot_with_storage(
        &self,
        params: MemoryRecentQueryParams,
        storage: &MemoryStorage,
    ) -> AppResult<RecentMemoryStateView> {
        self.memory
            .query_recent_memory_snapshot_with_storage(params, storage)
            .await
    }

    pub async fn query_recent_memory_markdown_and_snapshot(
        &self,
        params: MemoryRecentQueryParams,
    ) -> AppResult<(RecentMemoryStateView, String)> {
        self.memory
            .query_recent_memory_markdown_and_snapshot(params)
            .await
    }

    #[cfg(test)]
    pub async fn query_recent_memory_markdown_and_snapshot_with_storage(
        &self,
        params: MemoryRecentQueryParams,
        storage: &MemoryStorage,
    ) -> AppResult<(RecentMemoryStateView, String)> {
        self.memory
            .query_recent_memory_markdown_and_snapshot_with_storage(params, storage)
            .await
    }

    pub async fn get_memory_project_state_view(
        &self,
        project_slug: &str,
    ) -> AppResult<Option<MemoryProjectStateView>> {
        self.memory
            .get_memory_project_state_view(project_slug)
            .await
    }

    #[cfg(test)]
    pub async fn get_memory_project_state_view_with_storage(
        &self,
        project_slug: &str,
        storage: &MemoryStorage,
    ) -> AppResult<Option<MemoryProjectStateView>> {
        self.memory
            .get_memory_project_state_view_with_storage(project_slug, storage)
            .await
    }

    pub async fn update_memory_node_status_for_ui(
        &self,
        params: MemoryNodeStatusUpdateParams,
    ) -> AppResult<MemoryTreeNode> {
        self.memory.update_memory_node_status_for_ui(params).await
    }

    pub async fn refresh_memory_recent_state_view(
        &self,
        params: MemoryRecentRefreshParams,
    ) -> AppResult<RecentMemoryStateView> {
        self.memory.refresh_memory_recent_state_view(params).await
    }

    pub async fn commit_memory_topic_evolution_to(
        &self,
        payload: TopicEvolutionCommitPayload,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryCommitResult> {
        self.memory
            .commit_memory_topic_evolution_to(payload, storage)
            .await
    }

    pub async fn commit_memory_topic_evolution_with_scanned_to_turn_to(
        &self,
        payload: TopicEvolutionCommitPayload,
        scanned_to_turn: Option<u32>,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryCommitResult> {
        self.memory
            .commit_memory_topic_evolution_with_scanned_to_turn_to(
                payload,
                scanned_to_turn,
                storage,
            )
            .await
    }

    pub async fn commit_memory_topic_evolution(
        &self,
        payload: TopicEvolutionCommitPayload,
    ) -> AppResult<MemoryCommitResult> {
        self.memory.commit_memory_topic_evolution(payload).await
    }

    pub async fn commit_memory_topic_evolution_with_scanned_to_turn(
        &self,
        payload: TopicEvolutionCommitPayload,
        scanned_to_turn: Option<u32>,
    ) -> AppResult<MemoryCommitResult> {
        self.memory
            .commit_memory_topic_evolution_with_scanned_to_turn(payload, scanned_to_turn)
            .await
    }

    pub async fn update_memory_node_status_in(
        &self,
        node_id: &str,
        status: NodeStatus,
        project_slug: Option<&str>,
        window: Option<&str>,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryTreeNode> {
        self.memory
            .update_memory_node_status_in(node_id, status, project_slug, window, storage)
            .await
    }

    pub async fn update_memory_node_status(
        &self,
        node_id: &str,
        status: NodeStatus,
        project_slug: Option<&str>,
        window: Option<&str>,
    ) -> AppResult<MemoryTreeNode> {
        self.memory
            .update_memory_node_status(node_id, status, project_slug, window)
            .await
    }

    pub async fn advance_memory_session_watermark_in(
        &self,
        project_slug: &str,
        session_id: &str,
        turn: u32,
        storage: &MemoryStorage,
    ) -> AppResult<()> {
        self.memory
            .advance_memory_session_watermark_in(project_slug, session_id, turn, storage)
            .await
    }

    pub async fn advance_memory_session_watermark(
        &self,
        project_slug: &str,
        session_id: &str,
        turn: u32,
    ) -> AppResult<()> {
        self.memory
            .advance_memory_session_watermark(project_slug, session_id, turn)
            .await
    }

    pub async fn check_memory_session_watermark_in(
        &self,
        project_slug: &str,
        session_id: &str,
        storage: &MemoryStorage,
    ) -> AppResult<Option<u32>> {
        self.memory
            .check_memory_session_watermark_in(project_slug, session_id, storage)
            .await
    }

    pub async fn check_memory_session_watermark(
        &self,
        project_slug: &str,
        session_id: &str,
    ) -> AppResult<Option<u32>> {
        self.memory
            .check_memory_session_watermark(project_slug, session_id)
            .await
    }

    pub async fn reset_memory_watermarks_in(
        &self,
        project_slug: Option<&str>,
        storage: &MemoryStorage,
    ) -> AppResult<()> {
        self.memory
            .reset_memory_watermarks_in(project_slug, storage)
            .await
    }

    pub async fn reset_memory_watermarks(&self, project_slug: Option<&str>) -> AppResult<()> {
        self.memory.reset_memory_watermarks(project_slug).await
    }

    pub async fn get_project_memory_state_in(
        &self,
        project_slug: &str,
        storage: &MemoryStorage,
    ) -> AppResult<Option<ProjectMemoryState>> {
        self.memory
            .get_project_memory_state_in(project_slug, storage)
            .await
    }

    pub async fn get_project_memory_state(
        &self,
        project_slug: &str,
    ) -> AppResult<Option<ProjectMemoryState>> {
        self.memory.get_project_memory_state(project_slug).await
    }

    pub async fn memory_session_watermark_index(&self) -> AppResult<HashMap<String, u32>> {
        self.memory.memory_session_watermark_index().await
    }

    pub async fn memory_session_watermark_index_in(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<HashMap<String, u32>> {
        self.memory.memory_session_watermark_index_in(storage).await
    }

    pub async fn memory_session_reference_index(&self) -> AppResult<HashSet<String>> {
        self.memory.memory_session_reference_index().await
    }

    pub async fn memory_session_reference_index_in(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<HashSet<String>> {
        self.memory.memory_session_reference_index_in(storage).await
    }

    pub async fn record_memory_last_sync_in(
        &self,
        receipt: &LastSyncReceipt,
        storage: &MemoryStorage,
    ) -> AppResult<()> {
        self.memory
            .record_memory_last_sync_in(receipt, storage)
            .await
    }

    pub async fn record_memory_last_sync(&self, receipt: &LastSyncReceipt) -> AppResult<()> {
        self.memory.record_memory_last_sync(receipt).await
    }

    pub async fn get_memory_last_sync(&self) -> AppResult<Option<LastSyncReceipt>> {
        self.memory.get_memory_last_sync().await
    }
}
