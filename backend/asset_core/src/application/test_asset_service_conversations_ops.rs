//! Secondary pricing, AI, search, maintenance, and startup stub ops for
//! `test_asset_service_conversations.rs`, split to stay under the 1000-line limit.
#![allow(dead_code, unused_variables)]
use super::*;

impl ConversationsService {
    pub async fn get_model_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn get_model_pricing_catalog(&self) -> AppResult<ModelPricingCatalogDto> {
        unsupported()
    }
    pub async fn get_model_pricing_catalog_source(&self) -> AppResult<ModelPricingSourceDto> {
        unsupported()
    }
    pub async fn set_model_pricing_catalog_source(
        &self,
        _s: String,
    ) -> AppResult<ModelPricingSourceDto> {
        unsupported()
    }
    pub async fn reset_model_pricing_catalog_source(&self) -> AppResult<ModelPricingSourceDto> {
        unsupported()
    }
    pub async fn set_model_pricing_exchange_rate(
        &self,
        _r: f64,
    ) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn save_model_price_entry(
        &self,
        _e: ModelPriceEntryDto,
    ) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn rebind_model_pricing_alias(
        &self,
        _r: String,
        _t: Option<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn rebind_model_pricing_alias_with_fetcher<F>(
        &self,
        _r: String,
        _t: Option<String>,
        _f: F,
    ) -> AppResult<(ModelPricingStatusDto, Option<TaskHandle<usize>>)>
    where
        F: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        unsupported()
    }
    pub async fn set_model_pricing_lock(
        &self,
        _m: String,
        _l: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn set_model_pricing_ignored(
        &self,
        _r: String,
        _p: Option<String>,
        _i: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn list_model_tags(&self) -> AppResult<Vec<ModelTagDefinitionDto>> {
        unsupported()
    }
    pub async fn upsert_model_tag(
        &self,
        _i: ModelTagUpsertInputDto,
    ) -> AppResult<Vec<ModelTagDefinitionDto>> {
        unsupported()
    }
    pub async fn delete_model_tag(&self, _t: String) -> AppResult<Vec<ModelTagDefinitionDto>> {
        unsupported()
    }
    pub async fn reorder_model_tags(
        &self,
        _t: Vec<String>,
    ) -> AppResult<Vec<ModelTagDefinitionDto>> {
        unsupported()
    }
    pub async fn set_model_tags(
        &self,
        _m: String,
        _t: Vec<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        unsupported()
    }
    pub async fn ensure_models_priced_with_fetcher<F>(
        &self,
        _t: &[(String, String)],
        _f: F,
    ) -> AppResult<usize>
    where
        F: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        unsupported()
    }
    pub fn start_model_pricing_sync(
        &self,
        _force: bool,
        _t: Option<Vec<String>>,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>> {
        unsupported()
    }
    pub fn start_model_pricing_sync_with_fetcher<F>(
        &self,
        _force: bool,
        _f: F,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>>
    where
        F: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        unsupported()
    }
    pub async fn prepare_conversation_card_translation(
        &self,
        _p: ConversationTranslationRequest,
        _b: (agent_contracts::ProviderInstanceId, Option<String>),
    ) -> AppResult<PreparedConversationCardTranslation> {
        unsupported()
    }
    pub async fn execute_prepared_conversation_card_translation(
        &self,
        _p: PreparedConversationCardTranslation,
        _e: String,
        _c: AiExecutionCancellation,
        _pr: Option<Arc<dyn AiExecutionProgressSink>>,
    ) -> Result<AiExecutionResult, AiExecutionError> {
        unimplemented!("conversations stub")
    }
    pub fn check_binding_availability(
        &self,
        _b: AppResult<(agent_contracts::ProviderInstanceId, Option<String>)>,
    ) -> ActionAvailability {
        ActionAvailability
    }
    pub async fn translate_conversation_card(
        &self,
        _p: ConversationTranslationRequest,
        _b: (agent_contracts::ProviderInstanceId, Option<String>),
    ) -> AppResult<ConversationTranslationResult> {
        unsupported()
    }
    pub async fn optimize_prompt(
        &self,
        _p: PromptOptimizationRequest,
        _b: (agent_contracts::ProviderInstanceId, Option<String>),
    ) -> AppResult<PromptOptimizationResult> {
        unsupported()
    }
    pub async fn list_conversation_translation_models(
        &self,
        _b: AppResult<(agent_contracts::ProviderInstanceId, Option<String>)>,
    ) -> AppResult<ConversationTranslationModelsResult> {
        unsupported()
    }
    pub async fn cleanup_conversations(
        &self,
        _p: ConversationCleanupParams,
    ) -> AppResult<ConversationCleanupReport> {
        unsupported()
    }
    pub async fn list_conversation_cleanup_candidates(
        &self,
        _p: ConversationCleanupCandidateParams,
    ) -> AppResult<ConversationCleanupCandidateReport> {
        unsupported()
    }
    pub async fn audit_conversation_data(
        &self,
        _p: ConversationDataAuditParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn audit_conversation_data_with_progress<F>(
        &self,
        _p: ConversationDataAuditParams,
        _o: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        unsupported()
    }
    pub async fn audit_conversation_data_with_progress_and_cancellation<F>(
        &self,
        _p: ConversationDataAuditParams,
        _c: Option<&CancellationToken>,
        _o: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        unsupported()
    }
    pub async fn repair_conversation_data(
        &self,
        _p: ConversationDataRepairParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn repair_conversation_data_with_progress<F>(
        &self,
        _p: ConversationDataRepairParams,
        _o: F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        unsupported()
    }
    pub async fn repair_conversation_data_with_progress_and_cancellation<F>(
        &self,
        _p: ConversationDataRepairParams,
        _c: Option<&CancellationToken>,
        _o: &mut F,
    ) -> AppResult<Value>
    where
        F: FnMut(usize, usize, Option<String>) + Send,
    {
        unsupported()
    }
    pub async fn rollback_conversation_data(
        &self,
        _p: ConversationDataRollbackParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn preview_conversation_database_merge(
        &self,
        _p: impl Into<PathBuf>,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        unsupported()
    }
    pub async fn merge_conversation_database(
        &self,
        _p: ConversationDatabaseMergeParams,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        unsupported()
    }
    pub fn start_conversation_database_merge_task(
        &self,
        _p: ConversationDatabaseMergeParams,
    ) -> AppResult<TaskHandle<ConversationDatabaseMergeReport>> {
        unsupported()
    }
    pub async fn wait_conversation_database_merge_task(
        &self,
        _h: &TaskHandle<ConversationDatabaseMergeReport>,
    ) -> AppResult<ConversationDatabaseMergeReport> {
        unsupported()
    }
    pub async fn export_conversation_session(
        &self,
        _p: ConversationSessionExportParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn export_web_record_session(
        &self,
        _p: ConversationSessionExportParams,
    ) -> AppResult<Value> {
        unsupported()
    }
    pub async fn get_conversation_outline(
        &self,
        _p: ConversationOutlineParams,
    ) -> AppResult<ConversationOutline> {
        unsupported()
    }
    pub async fn get_conversation_outlines(
        &self,
        _ids: &[String],
        _d: ConversationOutlineDetailLevel,
    ) -> AppResult<ConversationOutline> {
        unsupported()
    }
    pub async fn get_conversation_outlines_with_layer(
        &self,
        _ids: &[String],
        _d: ConversationOutlineDetailLevel,
        _l: Option<String>,
    ) -> AppResult<ConversationOutline> {
        unsupported()
    }
    pub async fn get_conversation_card(
        &self,
        _p: ConversationCardGetParams,
    ) -> AppResult<ConversationCardDetail> {
        unsupported()
    }
    pub async fn search_recent_incremental_conversation_records(
        &self,
        _p: ConversationIncrementalSearchParams,
    ) -> AppResult<ConversationSearchResult> {
        unsupported()
    }
    pub async fn search_conversation_records_with_recent_deltas(
        &self,
        _p: ConversationSearchParams,
        _r: Option<usize>,
    ) -> AppResult<ConversationSearchResult> {
        unsupported()
    }
    pub fn start_conversation_content_search_task(
        &self,
        _p: ConversationSearchParams,
    ) -> AppResult<TaskHandle<ConversationSearchTaskSummary>> {
        unsupported()
    }
    pub fn get_conversation_content_search_task_result(
        &self,
        _p: ConversationSearchTaskResultGetParams,
    ) -> AppResult<Option<ConversationSearchResult>> {
        unsupported()
    }
    pub async fn list_conversation_sessions(
        &self,
        _p: ConversationSessionListParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        unsupported()
    }
    pub async fn get_conversation_session(
        &self,
        _p: ConversationSessionGetParams,
    ) -> AppResult<ConversationSessionDetail> {
        unsupported()
    }
    pub async fn get_conversation_session_outline(
        &self,
        _p: ConversationSessionOutlineParams,
    ) -> AppResult<ConversationOutline> {
        unsupported()
    }
    pub async fn list_web_record_sessions(
        &self,
        _p: ConversationSessionListParams,
    ) -> AppResult<Vec<ConversationSessionListItem>> {
        unsupported()
    }
    pub async fn get_web_record_session(
        &self,
        _p: ConversationSessionGetParams,
    ) -> AppResult<ConversationSessionDetail> {
        unsupported()
    }
    pub async fn search_conversation_records(
        &self,
        _p: ConversationSearchParams,
    ) -> AppResult<ConversationSearchResult> {
        unsupported()
    }
    pub async fn replay_conversation_session_projection(
        &self,
        _s: &str,
    ) -> AppResult<ConversationSessionDetail> {
        unsupported()
    }
    pub async fn list_conversation_turns(
        &self,
        _p: ConversationTurnListParams,
    ) -> AppResult<Vec<ConversationTurnDetail>> {
        unsupported()
    }
    pub async fn get_conversation_turn(
        &self,
        _p: ConversationTurnGetParams,
    ) -> AppResult<ConversationTurnDetail> {
        unsupported()
    }
    pub async fn list_conversation_blocks(
        &self,
        _p: ConversationBlockListParams,
    ) -> AppResult<Vec<ConversationBlockLocator>> {
        unsupported()
    }
    pub async fn get_conversation_block(
        &self,
        _p: ConversationBlockGetParams,
    ) -> AppResult<ConversationBlockDetail> {
        unsupported()
    }
    pub async fn update_conversation_part_translation(
        &self,
        _p: ConversationPartTranslationUpdateParams,
    ) -> AppResult<()> {
        unsupported()
    }
    pub async fn rebuild_conversation_search_index(
        &self,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        unsupported()
    }
    pub async fn rebuild_conversation_search_index_with_cancellation(
        &self,
        _c: Option<&CancellationToken>,
    ) -> AppResult<ConversationSearchIndexRebuildReport> {
        unsupported()
    }
    pub async fn get_conversation_search_index_status(
        &self,
    ) -> AppResult<ConversationSearchIndexStatus> {
        unsupported()
    }
    pub fn start_conversation_search_index_rebuild_task(
        &self,
    ) -> AppResult<TaskHandle<ConversationSearchIndexRebuildReport>> {
        unsupported()
    }
    pub async fn ensure_conversation_search_index_current(&self) -> AppResult<bool> {
        unsupported()
    }
    pub async fn get_conversation_usage_dashboard(
        &self,
        _f: UsageDashboardFilter,
    ) -> AppResult<UsageDashboardDto> {
        unsupported()
    }
}

#[async_trait::async_trait]
impl AccountConversationBindingPort for ConversationsService {
    async fn count_web_sessions_by_source(
        &self,
    ) -> AppResult<std::collections::HashMap<String, u64>> {
        Ok(std::collections::HashMap::new())
    }

    async fn resolve_web_binding_context(
        &self,
        _site_id: &str,
        _existing_source_id: Option<&str>,
    ) -> AppResult<ResolvedWebBindingContext> {
        Ok(ResolvedWebBindingContext {
            adapter_exists: false,
            existing_stream_adapter_id: None,
        })
    }

    async fn upsert_stream_tx(
        &self,
        _conn: &mut SqliteConnection,
        _spec: &AccountConversationStreamSpec,
    ) -> AppResult<()> {
        Ok(())
    }

    async fn purge_stream_history_tx(
        &self,
        _conn: &mut SqliteConnection,
        _source_id: &str,
    ) -> AppResult<()> {
        Ok(())
    }
}

pub fn migrate_legacy_default_search_index_dir_if_needed(_db_path: &Path) -> std::io::Result<()> {
    Ok(())
}
pub async fn migrate_legacy_plugin_ids_on_startup(_p: &SqlitePool, _h: &Path, _d: &Path) {}
pub async fn migrate_legacy_dev_override_packages_on_startup(_p: &SqlitePool) {}
pub fn discover_managed_conversation_adapters_at(
    _root: &Path,
) -> AppResult<Vec<ConversationAdapter>> {
    Ok(Vec::new())
}
pub async fn seed_discovered_conversation_adapters(
    _p: &SqlitePool,
    _a: &[ConversationAdapter],
) -> AppResult<()> {
    Ok(())
}
pub async fn initialize_plugin_enablements_once_on_startup(_p: &SqlitePool, _h: &Path) {}
pub async fn ensure_pricing_ledger_calibrated_sqlx(_p: &SqlitePool) -> AppResult<()> {
    Ok(())
}
pub async fn migrate_legacy_adapter_hashes(_p: &SqlitePool) -> AppResult<()> {
    Ok(())
}
pub async fn list_conversation_adapters_sqlx(
    _p: &SqlitePool,
) -> StoreResult<Vec<ConversationAdapter>> {
    Ok(Vec::new())
}
