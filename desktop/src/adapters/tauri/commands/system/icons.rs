use asset_service::brand_icons::{
    BrandIconRegistryView, IconRegistrySourceView, SetBrandIconOverrideParams,
};
use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;

#[tauri::command]
pub(crate) async fn list_brand_icons(
    state: State<'_, AppState>,
) -> RuntimeAppResult<BrandIconRegistryView> {
    AppService::from_runtime(&state.runtime)
        .list_brand_icons()
        .await
}

#[tauri::command]
pub(crate) async fn get_icon_registry_settings(
    state: State<'_, AppState>,
) -> RuntimeAppResult<IconRegistrySourceView> {
    AppService::from_runtime(&state.runtime)
        .get_icon_registry_settings()
        .await
}

#[tauri::command]
pub(crate) async fn set_icon_registry_source(
    state: State<'_, AppState>,
    source: String,
) -> RuntimeAppResult<IconRegistrySourceView> {
    AppService::from_runtime(&state.runtime)
        .set_icon_registry_source(&source)
        .await
}

#[tauri::command]
pub(crate) async fn reset_icon_registry_source(
    state: State<'_, AppState>,
) -> RuntimeAppResult<IconRegistrySourceView> {
    AppService::from_runtime(&state.runtime)
        .reset_icon_registry_source()
        .await
}

#[tauri::command]
pub(crate) async fn sync_icon_registry(state: State<'_, AppState>) -> RuntimeAppResult<TaskView> {
    AppService::from_runtime(&state.runtime)
        .sync_icon_registry()
        .await
}

#[tauri::command]
pub(crate) async fn set_brand_icon_override(
    state: State<'_, AppState>,
    brand_key: String,
    svg_content: Option<String>,
    display_icon: Option<String>,
    accent_color: Option<String>,
) -> RuntimeAppResult<BrandIconRegistryView> {
    let key_log = brand_key.clone();
    let result = AppService::from_runtime(&state.runtime)
        .set_brand_icon_override(SetBrandIconOverrideParams {
            brand_key,
            svg_content,
            display_icon,
            accent_color,
        })
        .await;
    if let Err(error) = &result {
        tracing::warn!(
            action = "brand_icon.override.set",
            brand_key = %key_log,
            %error,
            "设置品牌图标覆盖失败"
        );
    }
    result
}

#[tauri::command]
pub(crate) async fn reset_brand_icon_override(
    state: State<'_, AppState>,
    brand_key: String,
) -> RuntimeAppResult<BrandIconRegistryView> {
    AppService::from_runtime(&state.runtime)
        .reset_brand_icon_override(&brand_key)
        .await
}
