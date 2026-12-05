use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::accounts::{
    AccountDeleteResult, AccountVerifyResult, AccountView, SystemBrowserProfileView,
    WebAccountBrowserImportParams, WebAccountBrowserImportResult, WebAccountKeepaliveParams,
    WebAccountLoginParams, WebAccountManualImportParams, WebAccountManualImportResult,
    WebAccountsSyncParams,
};
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::TaskHandle;

/// 将 `AppService` 派发的后台任务句柄映射为前端展示所需的 `TaskView`。
fn task_view_from_handle<T>(state: &AppState, handle: TaskHandle<T>) -> RuntimeAppResult<TaskView> {
    let snapshot = state
        .runtime
        .task_runtime()
        .get(handle.task_id())
        .ok_or_else(|| AppError::NotFound(format!("任务未找到: {}", handle.task_id())))?;
    Ok(TaskView::from_snapshot(&snapshot))
}

#[tauri::command]
pub(crate) async fn list_accounts(
    state: State<'_, AppState>,
    params: Option<AccountListParams>,
) -> RuntimeAppResult<Vec<AccountView>> {
    AppService::from_runtime(&state.runtime)
        .list_accounts(params.unwrap_or_default())
        .await
}

#[tauri::command]
pub(crate) async fn get_account(
    state: State<'_, AppState>,
    account_id: String,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .get_account(&account_id)
        .await
}

#[tauri::command]
pub(crate) async fn create_account(
    state: State<'_, AppState>,
    params: AccountCreateParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .create_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn update_account(
    state: State<'_, AppState>,
    params: AccountUpdateParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .update_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn set_account_enabled(
    state: State<'_, AppState>,
    params: AccountSetEnabledParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .set_account_enabled(params)
        .await
}

#[tauri::command]
pub(crate) async fn verify_account(
    state: State<'_, AppState>,
    params: AccountVerifyParams,
) -> RuntimeAppResult<AccountVerifyResult> {
    AppService::from_runtime(&state.runtime)
        .verify_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn delete_account(
    state: State<'_, AppState>,
    params: AccountDeleteParams,
) -> RuntimeAppResult<AccountDeleteResult> {
    AppService::from_runtime(&state.runtime)
        .delete_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn list_system_browser_profiles(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<SystemBrowserProfileView>> {
    AppService::from_runtime(&state.runtime).list_system_browser_profiles()
}

#[tauri::command]
pub(crate) async fn import_web_account_from_browser_profile(
    state: State<'_, AppState>,
    params: WebAccountBrowserImportParams,
) -> RuntimeAppResult<WebAccountBrowserImportResult> {
    AppService::from_runtime(&state.runtime)
        .import_web_account_from_browser_profile(params)
        .await
}

#[tauri::command]
pub(crate) fn start_web_account_browser_import_task(
    state: State<'_, AppState>,
    params: WebAccountBrowserImportParams,
) -> RuntimeAppResult<TaskView> {
    let service = AppService::from_runtime(&state.runtime);
    let handle = service.start_web_account_browser_import_task(params)?;
    task_view_from_handle(&state, handle)
}

#[tauri::command]
pub(crate) async fn import_web_account_from_manual_input(
    state: State<'_, AppState>,
    params: WebAccountManualImportParams,
) -> RuntimeAppResult<WebAccountManualImportResult> {
    AppService::from_runtime(&state.runtime)
        .import_web_account_from_manual_input(params)
        .await
}

#[tauri::command]
pub(crate) fn start_web_accounts_sync_task(
    state: State<'_, AppState>,
    params: Option<WebAccountsSyncParams>,
) -> RuntimeAppResult<TaskView> {
    let service = AppService::from_runtime(&state.runtime);
    let handle = service.start_web_accounts_sync_task(params.unwrap_or_default())?;
    task_view_from_handle(&state, handle)
}

#[tauri::command]
pub(crate) fn start_web_account_login(
    state: State<'_, AppState>,
    params: WebAccountLoginParams,
) -> RuntimeAppResult<TaskView> {
    let service = AppService::from_runtime(&state.runtime);
    let handle = service.start_web_account_login(params)?;
    task_view_from_handle(&state, handle)
}

#[tauri::command]
pub(crate) async fn set_web_account_keepalive(
    state: State<'_, AppState>,
    params: WebAccountKeepaliveParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .set_web_account_keepalive(params)
        .await
}

#[tauri::command]
pub(crate) fn start_web_account_verify_task(
    state: State<'_, AppState>,
    params: AccountVerifyParams,
) -> RuntimeAppResult<TaskView> {
    let service = AppService::from_runtime(&state.runtime);
    let handle = service.start_web_account_verify_task(params)?;
    task_view_from_handle(&state, handle)
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
