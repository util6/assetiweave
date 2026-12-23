use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_core::contracts::*;
use asset_core::tasks::task_view::TaskView;
use asset_core::tasks::TaskHandle;
use asset_service::accounts::{
    AccountCreateParams, AccountDeleteParams, AccountDeleteResult, AccountListParams,
    AccountSetEnabledParams, AccountUpdateParams, AccountVerifyParams, AccountVerifyResult,
    AccountView,
};
use asset_service::web_bridge::{
    WebBridgePairingCodeView, WebBridgeStatusView, WebCompanionInstanceView, WebCompanionSyncParams,
};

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
        .accounts()
        .list_accounts(params.unwrap_or_default())
        .await
}

#[tauri::command]
pub(crate) async fn get_account(
    state: State<'_, AppState>,
    account_id: String,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .accounts()
        .get_account(&account_id)
        .await
}

#[tauri::command]
pub(crate) async fn create_account(
    state: State<'_, AppState>,
    params: AccountCreateParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .accounts()
        .create_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn update_account(
    state: State<'_, AppState>,
    params: AccountUpdateParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .accounts()
        .update_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn set_account_enabled(
    state: State<'_, AppState>,
    params: AccountSetEnabledParams,
) -> RuntimeAppResult<AccountView> {
    AppService::from_runtime(&state.runtime)
        .accounts()
        .set_account_enabled(params)
        .await
}

#[tauri::command]
pub(crate) async fn verify_account(
    state: State<'_, AppState>,
    params: AccountVerifyParams,
) -> RuntimeAppResult<AccountVerifyResult> {
    AppService::from_runtime(&state.runtime)
        .accounts()
        .verify_account(params)
        .await
}

#[tauri::command]
pub(crate) async fn delete_account(
    state: State<'_, AppState>,
    params: AccountDeleteParams,
) -> RuntimeAppResult<AccountDeleteResult> {
    AppService::from_runtime(&state.runtime)
        .accounts()
        .delete_account(params)
        .await
}

/// #410：本地网页桥接状态查询（监听端口、端口冲突诊断、已配对/在线实例数）。
#[tauri::command]
pub(crate) async fn get_local_web_bridge_status(
    state: State<'_, AppState>,
) -> RuntimeAppResult<WebBridgeStatusView> {
    AppService::from_runtime(&state.runtime)
        .web_bridge()
        .local_web_bridge_status()
        .await
}

/// #412：修改本地网页桥接端口并立即热重绑常驻监听。
#[tauri::command]
pub(crate) async fn set_local_web_bridge_port(
    state: State<'_, AppState>,
    port: u16,
) -> RuntimeAppResult<WebBridgeStatusView> {
    AppService::from_runtime(&state.runtime)
        .web_bridge()
        .set_local_web_bridge_port(port)
        .await
}

/// #410：生成内存存活、5 分钟有效、单次消费的 8 位数字配对码。
#[tauri::command]
pub(crate) fn generate_local_web_bridge_pairing_code(
    state: State<'_, AppState>,
) -> RuntimeAppResult<WebBridgePairingCodeView> {
    Ok(AppService::from_runtime(&state.runtime)
        .web_bridge()
        .generate_local_web_bridge_pairing_code())
}

/// #410：列出全部已配对的伴侣扩展实例（不含令牌或其摘要）。
#[tauri::command]
pub(crate) async fn list_web_companion_instances(
    state: State<'_, AppState>,
) -> RuntimeAppResult<Vec<WebCompanionInstanceView>> {
    AppService::from_runtime(&state.runtime)
        .web_bridge()
        .list_web_companion_instances()
        .await
}

/// #410：按实例独立撤销（解绑）一个已配对伴侣。
#[tauri::command]
pub(crate) async fn revoke_web_companion_instance(
    state: State<'_, AppState>,
    instance_id: String,
) -> RuntimeAppResult<bool> {
    AppService::from_runtime(&state.runtime)
        .web_bridge()
        .revoke_web_companion_instance(&instance_id)
        .await
}

/// #410：触发一次网页伴侣同步（ADR-0017 多阶段流水线；无在线伴侣时秒级跳过）。
#[tauri::command]
pub(crate) fn start_web_companion_sync_task(
    state: State<'_, AppState>,
    params: Option<WebCompanionSyncParams>,
) -> RuntimeAppResult<TaskView> {
    let service = AppService::from_runtime(&state.runtime);
    let handle = service
        .web_bridge()
        .start_web_companion_sync_task(params.unwrap_or_default())?;
    task_view_from_handle(&state, handle)
}

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
