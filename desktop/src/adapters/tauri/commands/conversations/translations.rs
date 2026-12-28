use agent_contracts::AiBusinessSlot;
use asset_service::ai_orchestration::{
    CardTranslationInput, CardTranslationOutput, PromptOptimizationInput, PromptOptimizationOutput,
};
use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_core::tasks::task_view::TaskView;
use asset_service::conversations::card_translation::{
    ActionAvailability, ConversationTranslationModelsResult,
};
use asset_service::conversations::ConversationPartTranslationUpdateParams;

#[tauri::command]
pub(crate) async fn check_translation_availability(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ActionAvailability> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .check_slot_availability(AiBusinessSlot::TranslationCard)
        .await
}

#[tauri::command]
pub(crate) async fn check_prompt_optimization_availability(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ActionAvailability> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .check_slot_availability(AiBusinessSlot::PromptOptimization)
        .await
}

#[tauri::command]
pub(crate) async fn translate_conversation_card(
    state: State<'_, AppState>,
    params: CardTranslationInput,
) -> RuntimeAppResult<CardTranslationOutput> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .run_card_translation(params)
        .await
}

#[tauri::command]
pub(crate) async fn optimize_prompt(
    state: State<'_, AppState>,
    params: PromptOptimizationInput,
) -> RuntimeAppResult<PromptOptimizationOutput> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .run_prompt_optimization(params)
        .await
}

#[tauri::command]
pub(crate) async fn list_conversation_translation_models(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ConversationTranslationModelsResult> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .list_slot_models(AiBusinessSlot::TranslationCard)
        .await
}

/// Reads the full「AI 业务绑定」view: five slots, their capability gates, the persisted
/// binding and every control-plane instance with its slot-specific verdict (#407).
#[tauri::command]
pub(crate) async fn list_ai_business_bindings(
    state: State<'_, AppState>,
) -> RuntimeAppResult<asset_service::agents::AiBusinessBindingsView> {
    AppService::from_runtime(&state.runtime)
        .ai_business_bindings()
        .await
}

/// Starts a silent (`user_visible: false`) 3-stage ADR-0017 `TaskPipeline` for card translation.
#[tauri::command]
pub(crate) async fn start_card_translation(
    state: State<'_, AppState>,
    params: CardTranslationInput,
) -> RuntimeAppResult<TaskView> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .start_card_translation_task(params)
}

#[tauri::command]
pub(crate) async fn update_conversation_part_translation(
    state: State<'_, AppState>,
    params: ConversationPartTranslationUpdateParams,
) -> RuntimeAppResult<()> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .update_conversation_part_translation(params)
        .await
}
