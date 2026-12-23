use asset_service::AppService;
use tauri::State;

use crate::adapters::app_state::AppState;
use asset_core::contracts::AppResult as RuntimeAppResult;
use asset_service::skills::*;
use asset_service::skills::{
    MigrateTargetToManifestResult, PhysicalMountStateDto, SkillDoctorReport, TargetReconcileResult,
};

#[tauri::command]
pub(crate) async fn list_asset_mounts(
    state: State<'_, AppState>,
    asset_id: Option<String>,
) -> RuntimeAppResult<Vec<AssetMount>> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .list_asset_mounts(asset_id.as_deref())
        .await
}

#[tauri::command]
pub(crate) async fn list_asset_mount_statuses(
    state: State<'_, AppState>,
    asset_id: Option<String>,
) -> RuntimeAppResult<Vec<AssetMountStatus>> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .list_asset_mount_statuses(asset_id.as_deref())
        .await
}

#[tauri::command]
pub(crate) async fn refresh_asset_mount_statuses(
    state: State<'_, AppState>,
    asset_id: Option<String>,
) -> RuntimeAppResult<Vec<AssetMountStatus>> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .refresh_asset_mount_statuses(asset_id.as_deref())
        .await;

    match &result {
        Ok(statuses) => {
            let mounted = statuses
                .iter()
                .filter(|status| status.state == PhysicalMountStateDto::Mounted)
                .count();
            let issues = statuses
                .iter()
                .filter(|status| {
                    matches!(
                        status.state,
                        PhysicalMountStateDto::Conflict | PhysicalMountStateDto::Broken
                    )
                })
                .count();
            tracing::info!(
                action = "mount_status.refresh",
                asset_id = ?asset_id,
                count = statuses.len(),
                mounted = mounted,
                issues = issues,
                "刷新挂载状态成功"
            );
        }
        Err(error) => tracing::error!(
            action = "mount_status.refresh",
            asset_id = ?asset_id,
            error = %error,
            "刷新挂载状态失败"
        ),
    }
    result
}

#[tauri::command]
pub(crate) async fn toggle_asset_mount(
    state: State<'_, AppState>,
    asset_id: String,
    profile_id: String,
) -> RuntimeAppResult<AssetMount> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .toggle_asset_mount(&asset_id, &profile_id)
        .await;

    if let Err(error) = &result {
        tracing::error!(
            action = "skill.mount.toggle",
            asset_id = %asset_id,
            profile_id = %profile_id,
            error = %error,
            "切换 skill 挂载失败"
        );
    }
    result
}

#[tauri::command]
pub(crate) async fn unmount_asset_mount(
    state: State<'_, AppState>,
    asset_id: String,
    profile_id: String,
) -> RuntimeAppResult<AssetMountUpdateResult> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .unmount_asset_by_id(&asset_id, &profile_id)
        .await;

    if let Err(error) = &result {
        tracing::error!(
            action = "skill.unmount.command",
            asset_id = %asset_id,
            profile_id = %profile_id,
            error = %error,
            "卸载 skill 命令失败"
        );
    }
    result
}

#[tauri::command]
pub(crate) async fn mount_asset_mount(
    state: State<'_, AppState>,
    asset_id: String,
    profile_id: String,
) -> RuntimeAppResult<AssetMountUpdateResult> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .mount_asset_by_id(&asset_id, &profile_id)
        .await;

    if let Err(error) = &result {
        tracing::error!(
            action = "skill.mount.command",
            asset_id = %asset_id,
            profile_id = %profile_id,
            error = %error,
            "挂载 skill 命令失败"
        );
    }
    result
}

#[tauri::command]
pub(crate) async fn set_asset_mount(
    state: State<'_, AppState>,
    asset_id: String,
    profile_id: String,
    enabled: bool,
    strategy: Option<DeploymentStrategy>,
) -> RuntimeAppResult<AssetMount> {
    let result = AppService::from_runtime(&state.runtime)
        .skills()
        .set_asset_mount(&asset_id, &profile_id, enabled, strategy)
        .await;

    if let Err(error) = &result {
        tracing::error!(
            action = "skill.mount.set",
            asset_id = %asset_id,
            profile_id = %profile_id,
            enabled = enabled,
            error = %error,
            "设置 skill 挂载关系失败"
        );
    }
    result
}

#[tauri::command]
pub(crate) async fn reconcile_target(
    state: State<'_, AppState>,
    target_id: Option<String>,
    dry_run: Option<bool>,
) -> RuntimeAppResult<Vec<TargetReconcileResult>> {
    let dry_run = dry_run.unwrap_or(false);
    let service = AppService::from_runtime(&state.runtime);
    if let Some(id) = target_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        Ok(vec![service.skills().reconcile_target(id, dry_run).await?])
    } else {
        service.skills().reconcile_all_targets(dry_run).await
    }
}

#[tauri::command]
pub(crate) async fn migrate_target_to_manifest(
    state: State<'_, AppState>,
    target_id: String,
    dry_run: Option<bool>,
) -> RuntimeAppResult<MigrateTargetToManifestResult> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .run_migrate_target_pipeline_task(target_id, dry_run.unwrap_or(false))
        .await
}

#[tauri::command]
pub(crate) async fn diagnose_skill_health(
    state: State<'_, AppState>,
) -> RuntimeAppResult<SkillDoctorReport> {
    AppService::from_runtime(&state.runtime)
        .skills()
        .diagnose_skill_health()
        .await
}
