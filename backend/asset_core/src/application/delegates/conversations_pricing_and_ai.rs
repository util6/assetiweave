use crate::backend::application::conversations::card_translation::{
    ActionAvailability, ConversationTranslationModelsResult, ConversationTranslationRequest,
    ConversationTranslationResult, PreparedConversationCardTranslation, PromptOptimizationRequest,
    PromptOptimizationResult,
};
use crate::backend::application::conversations::{
    ModelPriceEntryDto, ModelPricingCatalogDto, ModelPricingSourceDto, ModelPricingStatusDto,
    ModelPricingSyncResultDto, ModelTagDefinitionDto, ModelTagUpsertInputDto,
};
use crate::backend::application::{AppResult, AppService};
use crate::backend::infrastructure::agent_execution::{
    AiExecutionCancellation, AiExecutionError, AiExecutionProgressSink, AiExecutionResult,
};
use crate::backend::infrastructure::tasks::TaskHandle;
use agent_contracts::AiBusinessSlot;
use std::sync::Arc;

#[cfg(test)]
use crate::backend::infrastructure::conversations::pricing_fetcher::TieredFetchOutcome;

impl AppService {
    pub async fn get_model_pricing_status(&self) -> AppResult<ModelPricingStatusDto> {
        self.conversations.get_model_pricing_status().await
    }

    pub async fn get_model_pricing_catalog(&self) -> AppResult<ModelPricingCatalogDto> {
        self.conversations.get_model_pricing_catalog().await
    }

    pub async fn get_model_pricing_catalog_source(&self) -> AppResult<ModelPricingSourceDto> {
        self.conversations.get_model_pricing_catalog_source().await
    }

    pub async fn set_model_pricing_catalog_source(
        &self,
        source: String,
    ) -> AppResult<ModelPricingSourceDto> {
        self.conversations
            .set_model_pricing_catalog_source(source)
            .await
    }

    pub async fn reset_model_pricing_catalog_source(&self) -> AppResult<ModelPricingSourceDto> {
        self.conversations
            .reset_model_pricing_catalog_source()
            .await
    }

    pub async fn set_model_pricing_exchange_rate(
        &self,
        rate: f64,
    ) -> AppResult<ModelPricingStatusDto> {
        self.conversations
            .set_model_pricing_exchange_rate(rate)
            .await
    }

    pub async fn save_model_price_entry(
        &self,
        entry: ModelPriceEntryDto,
    ) -> AppResult<ModelPricingStatusDto> {
        self.conversations.save_model_price_entry(entry).await
    }

    pub async fn rebind_model_pricing_alias(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        self.conversations
            .rebind_model_pricing_alias(raw_model, target_model_id)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn rebind_model_pricing_alias_with_fetcher<Fetch>(
        &self,
        raw_model: String,
        target_model_id: Option<String>,
        fetcher: Fetch,
    ) -> AppResult<(ModelPricingStatusDto, Option<TaskHandle<usize>>)>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.conversations
            .rebind_model_pricing_alias_with_fetcher(raw_model, target_model_id, fetcher)
            .await
    }

    pub async fn set_model_pricing_lock(
        &self,
        model_id: String,
        locked: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        self.conversations
            .set_model_pricing_lock(model_id, locked)
            .await
    }

    pub async fn set_model_pricing_ignored(
        &self,
        raw_model: String,
        provider: Option<String>,
        ignored: bool,
    ) -> AppResult<ModelPricingStatusDto> {
        self.conversations
            .set_model_pricing_ignored(raw_model, provider, ignored)
            .await
    }

    pub async fn list_model_tags(&self) -> AppResult<Vec<ModelTagDefinitionDto>> {
        self.conversations.list_model_tags().await
    }

    pub async fn upsert_model_tag(
        &self,
        input: ModelTagUpsertInputDto,
    ) -> AppResult<Vec<ModelTagDefinitionDto>> {
        self.conversations.upsert_model_tag(input).await
    }

    pub async fn delete_model_tag(&self, tag_id: String) -> AppResult<Vec<ModelTagDefinitionDto>> {
        self.conversations.delete_model_tag(tag_id).await
    }

    pub async fn reorder_model_tags(
        &self,
        tag_ids: Vec<String>,
    ) -> AppResult<Vec<ModelTagDefinitionDto>> {
        self.conversations.reorder_model_tags(tag_ids).await
    }

    pub async fn set_model_tags(
        &self,
        model_id: String,
        tag_ids: Vec<String>,
    ) -> AppResult<ModelPricingStatusDto> {
        self.conversations.set_model_tags(model_id, tag_ids).await
    }

    #[cfg(test)]
    pub(crate) async fn ensure_models_priced_with_fetcher<Fetch>(
        &self,
        targets: &[(String, String)],
        fetcher: Fetch,
    ) -> AppResult<usize>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.conversations
            .ensure_models_priced_with_fetcher(targets, fetcher)
            .await
    }

    pub fn start_model_pricing_sync(
        &self,
        force: bool,
        target_models: Option<Vec<String>>,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>> {
        self.conversations
            .start_model_pricing_sync(force, target_models)
    }

    #[cfg(test)]
    pub(crate) fn start_model_pricing_sync_with_fetcher<Fetch>(
        &self,
        force: bool,
        fetcher: Fetch,
    ) -> AppResult<TaskHandle<ModelPricingSyncResultDto>>
    where
        Fetch: FnOnce(f64) -> (f64, TieredFetchOutcome) + Send + 'static,
    {
        self.conversations
            .start_model_pricing_sync_with_fetcher(force, fetcher)
    }

    pub async fn prepare_conversation_card_translation(
        &self,
        params: ConversationTranslationRequest,
    ) -> AppResult<PreparedConversationCardTranslation> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await?;
        self.conversations
            .prepare_conversation_card_translation(params, (binding.instance_id, binding.model))
            .await
    }

    pub async fn execute_prepared_conversation_card_translation(
        &self,
        prepared: PreparedConversationCardTranslation,
        execution_id: String,
        cancellation: AiExecutionCancellation,
        progress: Option<Arc<dyn AiExecutionProgressSink>>,
    ) -> Result<AiExecutionResult, AiExecutionError> {
        self.conversations
            .execute_prepared_conversation_card_translation(
                prepared,
                execution_id,
                cancellation,
                progress,
            )
            .await
    }

    pub async fn check_translation_availability(&self) -> AppResult<ActionAvailability> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await
            .map(|b| (b.instance_id, b.model));
        Ok(self.conversations.check_binding_availability(binding))
    }

    pub async fn check_prompt_optimization_availability(&self) -> AppResult<ActionAvailability> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::PromptOptimization)
            .await
            .map(|b| (b.instance_id, b.model));
        Ok(self.conversations.check_binding_availability(binding))
    }

    pub async fn translate_conversation_card(
        &self,
        params: ConversationTranslationRequest,
    ) -> AppResult<ConversationTranslationResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await?;
        self.conversations
            .translate_conversation_card(params, (binding.instance_id, binding.model))
            .await
    }

    pub async fn optimize_prompt(
        &self,
        params: PromptOptimizationRequest,
    ) -> AppResult<PromptOptimizationResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::PromptOptimization)
            .await?;
        self.conversations
            .optimize_prompt(params, (binding.instance_id, binding.model))
            .await
    }

    pub async fn list_conversation_translation_models(
        &self,
    ) -> AppResult<ConversationTranslationModelsResult> {
        let binding = self
            .resolve_ai_binding(AiBusinessSlot::TranslationCard)
            .await
            .map(|b| (b.instance_id, b.model));
        self.conversations
            .list_conversation_translation_models(binding)
            .await
    }
}
