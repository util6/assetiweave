use crate::conversations::{
    ConversationBlockDetail, ConversationBlockGetParams, ConversationBlockListParams,
    ConversationBlockLocator, ConversationCardDetail, ConversationCardGetParams,
    ConversationCleanupCandidateParams, ConversationCleanupCandidateReport,
    ConversationCleanupParams, ConversationCleanupReport, ConversationDataAuditParams,
    ConversationDataRepairParams, ConversationDataRollbackParams, ConversationDatabaseMergeParams,
    ConversationDatabaseMergeReport, ConversationIncrementalSearchParams, ConversationOutline,
    ConversationOutlineDetailLevel, ConversationOutlineParams,
    ConversationPartTranslationUpdateParams, ConversationSearchIndexRebuildReport,
    ConversationSearchIndexStatus, ConversationSearchParams, ConversationSearchResult,
    ConversationSearchTaskResultGetParams, ConversationSearchTaskSummary,
    ConversationSessionDetail, ConversationSessionExportParams, ConversationSessionGetParams,
    ConversationSessionListItem, ConversationSessionListParams, ConversationSessionOutlineParams,
    ConversationTurnDetail, ConversationTurnGetParams, ConversationTurnListParams,
    UsageDashboardDto, UsageDashboardFilter,
};
use crate::AppService;
use asset_core::contracts::AppResult;
use asset_core::tasks::TaskHandle;
use serde_json::Value;
use std::path::PathBuf;
use tokio_util::sync::CancellationToken;

impl AppService {
    pub async fn cleanup_conversations(
        &self,
        params: ConversationCleanupParams,
    ) -> AppResult<ConversationCleanupReport> {
        self.conversations.cleanup_conversations(params).await
    }

    pub async fn list_conversation_cleanup_candidates(
        &self,
        params: ConversationCleanupCandidateParams,
    ) -> AppResult<ConversationCleanupCandidateReport> {
        self.conversations
            .list_conversation_cleanup_candidates(params)
            .await
    }

    pub async fn audit_conversation_data(
        &self,
        params: ConversationDataAuditParams,
    ) -> AppResult<Value> {
        self.conversations.audit_conversation_data(params).await
    }

    pub async fn audit_conversation_data_with_progress<F>(
        &self,
        params: ConversationDataAuditParams,
        on_progress: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        self.conversations
            .audit_conversation_data_with_progress(params, on_progress)
            .await
    }

    pub async fn audit_conversation_data_with_progress_and_cancellation<F>(
        &self,
        params: ConversationDataAuditParams,
        cancellation: Option<&CancellationToken>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        self.conversations
            .audit_conversation_data_with_progress_and_cancellation(
                params,
                cancellation,
                on_progress,
            )
            .await
    }

    pub async fn repair_conversation_data(
        &self,
        params: ConversationDataRepairParams,
    ) -> AppResult<Value> {
        self.conversations.repair_conversation_data(params).await
    }

    pub async fn repair_conversation_data_with_progress<F>(
        &self,
        params: ConversationDataRepairParams,
        on_progress: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        self.conversations
            .repair_conversation_data_with_progress(params, on_progress)
            .await
    }

    pub async fn repair_conversation_data_with_progress_and_cancellation<F>(
        &self,
        params: ConversationDataRepairParams,
        cancellation: Option<&CancellationToken>,
        on_progress: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        self.conversations
            .repair_conversation_data_with_progress_and_cancellation(
                params,
                cancellation,
                on_progress,
            )
            .await
    }

    pub async fn rollback_conversation_data(
        &self,
        params: ConversationDataRollbackParams,
    ) -> AppResult<Value> {
        self.conversations.rollback_conversation_data(params).await
    }

    pub async fn preview_conversation_database_merge(
        &self,
        peer_db_path: impl Into<PathBuf>,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        self.conversations
            .preview_conversation_database_merge(peer_db_path)
            .await
    }

    pub async fn merge_conversation_database(
        &self,
        params: ConversationDatabaseMergeParams,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        self.conversations.merge_conversation_database(params).await
    }

    pub fn start_conversation_database_merge_task(
        &self,
        params: ConversationDatabaseMergeParams,
    ) -> AppResult<TaskHandle<ConversationDatabaseMergeReport>> {
        self.conversations
            .start_conversation_database_merge_task(params)
    }

    pub async fn wait_conversation_database_merge_task(
        &self,
        handle: &TaskHandle<ConversationDatabaseMergeReport>,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        self.conversations
            .wait_conversation_database_merge_task(handle)
            .await
    }

    pub async fn export_conversation_session(
        &self,
        params: ConversationSessionExportParams,
    ) -> AppResult<Value> {
        self.conversations.export_conversation_session(params).await
    }

    pub async fn export_web_record_session(
        &self,
        params: ConversationSessionExportParams,
    ) -> AppResult<Value> {
        self.conversations.export_web_record_session(params).await
    }

    pub async fn get_conversation_outline(
        &self,
        params: ConversationOutlineParams,
    ) -> AppResult<ConversationOutline> {
        self.conversations.get_conversation_outline(params).await
    }

    pub async fn get_conversation_outlines(
        &self,
        ids: &[String],
        detail_level: ConversationOutlineDetailLevel,
    ) -> AppResult<ConversationOutline> {
        self.conversations
            .get_conversation_outlines(ids, detail_level)
            .await
    }

    pub async fn get_conversation_outlines_with_layer(
        &self,
        ids: &[String],
        detail_level: ConversationOutlineDetailLevel,
        layer: Option<String>,
    ) -> AppResult<ConversationOutline> {
        self.conversations
            .get_conversation_outlines_with_layer(ids, detail_level, layer)
            .await
    }

    pub async fn get_conversation_card(
        &self,
        params: ConversationCardGetParams,
    ) -> AppResult<ConversationCardDetail> {
        self.conversations.get_conversation_card(params).await
    }

    pub async fn search_recent_incremental_conversation_records(
        &self,
        params: ConversationIncrementalSearchParams,
    ) -> AppResult<ConversationSearchResult> {
        self.conversations
            .search_recent_incremental_conversation_records(params)
            .await
    }

    pub async fn search_conversation_records_with_recent_deltas(
        &self,
        params: ConversationSearchParams,
        recent_run_limit: Option<usize>,
    ) -> AppResult<ConversationSearchResult> {
        self.conversations
            .search_conversation_records_with_recent_deltas(params, recent_run_limit)
            .await
    }

    pub fn start_conversation_content_search_task(
        &self,
        params: ConversationSearchParams,
    ) -> AppResult<TaskHandle<ConversationSearchTaskSummary>> {
        self.conversations
            .start_conversation_content_search_task(params)
    }

    pub fn get_conversation_content_search_task_result(
        &self,
        params: ConversationSearchTaskResultGetParams,
    ) -> AppResult<Option<ConversationSearchResult>> {
        self.conversations
            .get_conversation_content_search_task_result(params)
    }

    pub async fn list_conversation_sessions(
        &self,
        params: ConversationSessionListParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        self.conversations.list_conversation_sessions(params).await
    }

    pub async fn get_conversation_session(
        &self,
        params: ConversationSessionGetParams,
    ) -> AppResult<ConversationSessionDetail> {
        self.conversations.get_conversation_session(params).await
    }

    pub async fn get_conversation_session_outline(
        &self,
        params: ConversationSessionOutlineParams,
    ) -> AppResult<ConversationOutline> {
        self.conversations
            .get_conversation_session_outline(params)
            .await
    }

    pub async fn list_web_record_sessions(
        &self,
        params: ConversationSessionListParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        self.conversations.list_web_record_sessions(params).await
    }

    pub async fn get_web_record_session(
        &self,
        params: ConversationSessionGetParams,
    ) -> AppResult<ConversationSessionDetail> {
        self.conversations.get_web_record_session(params).await
    }

    pub async fn search_conversation_records(
        &self,
        params: ConversationSearchParams,
    ) -> AppResult<ConversationSearchResult> {
        self.conversations.search_conversation_records(params).await
    }

    pub async fn replay_conversation_session_projection(
        &self,
        session_id: &str,
    ) -> AppResult<ConversationSessionDetail> {
        self.conversations
            .replay_conversation_session_projection(session_id)
            .await
    }

    pub async fn list_conversation_turns(
        &self,
        params: ConversationTurnListParams,
    ) -> AppResult<Vec<ConversationTurnDetail>> {
        self.conversations.list_conversation_turns(params).await
    }

    pub async fn get_conversation_turn(
        &self,
        params: ConversationTurnGetParams,
    ) -> AppResult<ConversationTurnDetail> {
        self.conversations.get_conversation_turn(params).await
    }

    pub async fn list_conversation_blocks(
        &self,
        params: ConversationBlockListParams,
    ) -> AppResult<Vec<ConversationBlockLocator>> {
        self.conversations.list_conversation_blocks(params).await
    }

    pub async fn get_conversation_block(
        &self,
        params: ConversationBlockGetParams,
    ) -> AppResult<ConversationBlockDetail> {
        self.conversations.get_conversation_block(params).await
    }

    pub async fn update_conversation_part_translation(
        &self,
        params: ConversationPartTranslationUpdateParams,
    ) -> AppResult<()> {
        self.conversations
            .update_conversation_part_translation(params)
            .await
    }

    pub async fn rebuild_conversation_search_index(
        &self,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        self.conversation_search
            .rebuild_conversation_search_index()
            .await
    }

    pub async fn rebuild_conversation_search_index_with_cancellation(
        &self,
        cancellation: Option<&CancellationToken>,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        self.conversation_search
            .rebuild_conversation_search_index_with_cancellation(cancellation)
            .await
    }

    pub async fn get_conversation_search_index_status(
        &self,
    ) -> AppResult<ConversationSearchIndexStatus> {
        self.conversation_search
            .get_conversation_search_index_status()
            .await
    }

    pub fn start_conversation_search_index_rebuild_task(
        &self,
    ) -> AppResult<TaskHandle<ConversationSearchIndexRebuildReport>> {
        self.conversation_search
            .start_conversation_search_index_rebuild_task()
    }

    pub async fn ensure_conversation_search_index_current(&self) -> AppResult<bool> {
        self.conversation_search
            .ensure_conversation_search_index_current()
            .await
    }

    pub async fn get_conversation_usage_dashboard(
        &self,
        filter: UsageDashboardFilter,
    ) -> AppResult<UsageDashboardDto> {
        self.conversations
            .get_conversation_usage_dashboard(filter)
            .await
    }
}
