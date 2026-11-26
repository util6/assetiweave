use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::accounts::{
    AccountDeleteResult, AccountVerifyResult, AccountView,
};
use crate::backend::application::prelude::*;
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

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
