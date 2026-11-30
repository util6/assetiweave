use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::accounts::{
    AccountDeleteResult, AccountVerifyResult, AccountView, SystemBrowserProfileView,
    WebAccountBrowserImportParams, WebAccountBrowserImportResult, WebAccountManualImportParams,
    WebAccountManualImportResult,
};
use crate::backend::application::prelude::*;
use crate::backend::application::system::TaskView;
use crate::backend::application::AppResult as RuntimeAppResult;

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
    let snapshot = state
        .runtime
        .task_runtime()
        .get(handle.task_id())
        .ok_or_else(|| AppError::NotFound(format!("任务未找到: {}", handle.task_id())))?;
    Ok(TaskView::from_snapshot(&snapshot))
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

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
