//! 模型定价与计费相关 Tauri Commands
//!
//! 负责模型价格在线同步、汇率维护、本地单价自定修改与价格状态查询。

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppError;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::conversations::{
    FillCustomPricesResultDto, ModelPriceEntryDto, ModelPricingCatalogDto, ModelPricingSourceDto,
    ModelPricingStatusDto, ModelTagDefinitionDto, ModelTagUpsertInputDto,
};
use asset_service::AppService;
use tauri::State;

fn start_model_pricing_sync(
    runtime: std::sync::Arc<asset_service::AppHost>,
    background_tasks: std::sync::Arc<
        crate::adapters::tauri::background_tasks::BackgroundTaskRegistry,
    >,
    force: bool,
    models: Option<Vec<String>>,
) -> RuntimeAppResult<asset_core::tasks::task_view::TaskView> {
    let handle = AppService::from_runtime(&runtime)
        .conversations()
        .start_model_pricing_sync(force, models)?;
    let task_runtime = background_tasks
        .task_runtime()
        .ok_or_else(|| AppError::Conflict("TaskRuntime 未初始化".to_string()))?;
    let snapshot = task_runtime.get(handle.task_id()).ok_or_else(|| {
        AppError::NotFound(format!("background task not found: {}", handle.task_id()))
    })?;
    Ok(asset_core::tasks::task_view::TaskView::from_snapshot(
        &snapshot,
    ))
}

#[tauri::command]
pub(crate) fn update_model_pricing_catalog(
    state: State<'_, AppState>,
    force: Option<bool>,
    models: Option<Vec<String>>,
) -> RuntimeAppResult<asset_core::tasks::task_view::TaskView> {
    start_model_pricing_sync(
        state.runtime.clone(),
        state.background_tasks.clone(),
        force.unwrap_or(false),
        models,
    )
}

#[tauri::command]
pub(crate) async fn get_model_pricing_status(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .get_model_pricing_status()
        .await
}

#[tauri::command]
pub(crate) async fn get_model_pricing_catalog(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ModelPricingCatalogDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .get_model_pricing_catalog()
        .await
}

#[tauri::command]
pub(crate) async fn get_model_pricing_catalog_source(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ModelPricingSourceDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .get_model_pricing_catalog_source()
        .await
}

#[tauri::command]
pub(crate) async fn set_model_pricing_catalog_source(
    state: State<'_, AppState>,
    source: String,
) -> RuntimeAppResult<ModelPricingSourceDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .set_model_pricing_catalog_source(source)
        .await
}

#[tauri::command]
pub(crate) async fn reset_model_pricing_catalog_source(
    state: State<'_, AppState>,
) -> RuntimeAppResult<ModelPricingSourceDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .reset_model_pricing_catalog_source()
        .await
}

#[tauri::command]
pub(crate) fn get_model_pricing_sync_task(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Option<asset_core::tasks::task_view::TaskView>> {
    let tenant_id = "default".to_string();
    let task_runtime = state
        .background_tasks
        .task_runtime()
        .ok_or_else(|| AppError::Conflict("TaskRuntime 未初始化".to_string()))?;
    Ok(task_runtime
        .list_for_tenant(
            &tenant_id,
            asset_core::tasks::TaskFilter {
                kind: Some(asset_core::tasks::TaskKind::ModelPricingSync),
                ..Default::default()
            },
        )
        .into_iter()
        .max_by(|left, right| left.started_at.cmp(&right.started_at))
        .map(|snapshot| asset_core::tasks::task_view::TaskView::from_snapshot(&snapshot)))
}

#[tauri::command]
pub(crate) async fn set_model_pricing_exchange_rate(
    state: State<'_, AppState>,
    rate: f64,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .set_model_pricing_exchange_rate(rate)
        .await
}

#[tauri::command]
pub(crate) async fn save_model_price_entry(
    state: State<'_, AppState>,
    entry: ModelPriceEntryDto,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .save_model_price_entry(entry)
        .await
}

#[tauri::command]
pub(crate) async fn rebind_model_pricing_alias(
    state: State<'_, AppState>,
    raw_model: String,
    target_model_id: Option<String>,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .rebind_model_pricing_alias(raw_model, target_model_id)
        .await
}

#[tauri::command]
pub(crate) async fn clear_model_custom_price(
    state: State<'_, AppState>,
    model_id: String,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .clear_model_custom_price(model_id)
        .await
}

#[tauri::command]
pub(crate) async fn fill_missing_custom_prices_from_api(
    state: State<'_, AppState>,
) -> RuntimeAppResult<FillCustomPricesResultDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .fill_missing_custom_prices_from_api()
        .await
}

#[tauri::command]
pub(crate) async fn set_model_pricing_ignored(
    state: State<'_, AppState>,
    raw_model: String,
    provider: Option<String>,
    ignored: bool,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .set_model_pricing_ignored(raw_model, provider, ignored)
        .await
}

#[tauri::command]
pub(crate) async fn list_model_tags(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .list_model_tags()
        .await
}

#[tauri::command]
pub(crate) async fn upsert_model_tag(
    state: State<'_, AppState>,
    input: ModelTagUpsertInputDto,
) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .upsert_model_tag(input)
        .await
}

#[tauri::command]
pub(crate) async fn delete_model_tag(
    state: State<'_, AppState>,
    tag_id: String,
) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .delete_model_tag(tag_id)
        .await
}

#[tauri::command]
pub(crate) async fn reorder_model_tags(
    state: State<'_, AppState>,
    tag_ids: Vec<String>,
) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .reorder_model_tags(tag_ids)
        .await
}

#[tauri::command]
pub(crate) async fn set_model_tags(
    state: State<'_, AppState>,
    model_id: String,
    tag_ids: Vec<String>,
) -> RuntimeAppResult<ModelPricingStatusDto> {
    AppService::from_runtime(&state.runtime)
        .conversations()
        .set_model_tags(model_id, tag_ids)
        .await
}
