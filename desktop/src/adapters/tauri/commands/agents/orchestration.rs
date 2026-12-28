use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::ai_orchestration::{
    CapabilityRunDetail, CapabilityRunGateRecord, CapabilityRunRecord, GateDecideParams,
    GateDecisionOutcome, GateListParams, RunIdParams, RunListParams,
};
use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;

#[tauri::command]
pub(crate) async fn list_orchestration_runs(
    state: State<'_, AppState>,
    params: RunListParams,
) -> RuntimeAppResult<Vec<CapabilityRunRecord>> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .list_runs(params)
        .await
}

#[tauri::command]
pub(crate) async fn get_orchestration_run(
    state: State<'_, AppState>,
    params: RunIdParams,
) -> RuntimeAppResult<CapabilityRunDetail> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .get_run(params)
        .await
}

#[tauri::command]
pub(crate) async fn cancel_orchestration_run(
    state: State<'_, AppState>,
    params: RunIdParams,
) -> RuntimeAppResult<CapabilityRunRecord> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .cancel_run(params)
        .await
}

#[tauri::command]
pub(crate) async fn list_orchestration_gates(
    state: State<'_, AppState>,
    params: GateListParams,
) -> RuntimeAppResult<Vec<CapabilityRunGateRecord>> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .list_gates(params)
        .await
}

#[tauri::command]
pub(crate) async fn decide_orchestration_gate(
    state: State<'_, AppState>,
    params: GateDecideParams,
) -> RuntimeAppResult<GateDecisionOutcome> {
    AppService::from_runtime(&state.runtime)
        .ai_orchestration()
        .decide_gate(params)
        .await
}
