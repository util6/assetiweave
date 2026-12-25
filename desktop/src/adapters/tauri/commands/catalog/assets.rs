use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::skills::*;
use asset_service::skills::{Asset, AssetKind, CatalogAsset};

#[tauri::command]
pub(crate) async fn list_assets(
    state: State<'_, AppState>,
    kind: Option<AssetKind>,
) -> RuntimeAppResult<Vec<CatalogAsset>> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .list_assets(ListAssetsParams { kind })
        .await
}

#[tauri::command]
pub(crate) async fn get_skill_invocation_stats(
    state: State<'_, AppState>,
) -> RuntimeAppResult<asset_core::contracts::SkillInvocationStatsSummary> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .get_skill_invocation_stats()
        .await
}

#[tauri::command]
pub(crate) async fn list_skill_local_path_remappings(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<asset_core::contracts::SkillLocalPathRemappingEntry>> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .list_skill_local_path_remappings()
        .await
}

#[tauri::command]
pub(crate) async fn save_skill_local_path_remapping(
    state: State<'_, AppState>,
    raw_path: String,
    target_skill_id: String,
) -> RuntimeAppResult<asset_core::contracts::SkillLocalPathRemappingEntry> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .save_skill_local_path_remapping(raw_path, target_skill_id)
        .await
}

#[tauri::command]
pub(crate) async fn delete_skill_local_path_remapping(
    state: State<'_, AppState>,
    raw_path: String,
) -> RuntimeAppResult<bool> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .delete_skill_local_path_remapping(raw_path)
        .await
}

#[tauri::command]
pub(crate) async fn list_source_assets(
    state: State<'_, AppState>,
    kind: Option<AssetKind>,
) -> RuntimeAppResult<Vec<CatalogAsset>> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .list_source_assets(kind)
        .await
}

#[tauri::command]
pub(crate) async fn update_asset_description(
    state: State<'_, AppState>,
    asset_id: String,
    description: Option<String>,
) -> RuntimeAppResult<Asset> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .update_asset_description(asset_id.clone(), description)
        .await;

    match &result {
        Ok(asset) => tracing::info!(
            action = "asset.update_description",
            asset_id = %asset.id,
            asset_name = %asset.name,
            asset_kind = ?asset.kind,
            "更新资产说明成功"
        ),
        Err(error) => tracing::error!(
            action = "asset.update_description",
            asset_id = %asset_id,
            error = %error,
            "更新资产说明失败"
        ),
    }
    result
}

#[tauri::command]
pub(crate) async fn delete_asset(
    state: State<'_, AppState>,
    asset_id: String,
    unmount: Option<bool>,
) -> RuntimeAppResult<Asset> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .delete_asset(asset_id.clone(), unmount.unwrap_or(false))
        .await;

    match &result {
        Ok(asset) => tracing::info!(
            action = "asset.delete",
            asset_id = %asset.id,
            asset_name = %asset.name,
            asset_kind = ?asset.kind,
            "删除资产成功"
        ),
        Err(error) => tracing::error!(
            action = "asset.delete",
            asset_id = %asset_id,
            error = %error,
            "删除资产失败"
        ),
    }
    result
}
