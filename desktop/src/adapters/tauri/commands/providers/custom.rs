use asset_service::AppService;
use std::sync::Arc;

use tauri::State;

use crate::adapters::app_state::AppState;
use crate::backend::application::prelude::*;
use crate::backend::application::AppResult as RuntimeAppResult;
use crate::backend::infrastructure::tasks::{
    stages, task_context::TaskContext, ConflictPolicy, InfraError, InfraResult, PipelineDescriptor,
    TaskKind, TaskOutput, TaskSpec,
};
use agent_providers::{
    acp_market::runtime_driver_for_agent, CustomRuntimeRegistration, DriverKind,
    ProviderInstanceConfig, ProviderInstanceId, ProviderInstanceRecord, ProviderService,
    ProviderServiceError,
};

use super::instances::ProviderInstanceView;

#[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterCustomProviderRuntimeParams {
    pub(crate) display_name: String,
    pub(crate) executable: String,
    #[serde(default)]
    pub(crate) args: Vec<String>,
}

fn fnv1a_32(input: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in input.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Derives a valid `ProviderInstanceId` slug (`^[a-zA-Z][a-zA-Z0-9_-]*$`) from a
/// free-form display name, prefixed with `custom-` so it always starts with a letter.
///
/// Non-ASCII display names that produce an empty ASCII stem fall back to a
/// deterministic short hash (`custom-acp-<8hex>`) instead of colliding on `"custom-acp"`.
fn slugify_instance_id(display_name: &str) -> String {
    let mut sanitized = String::with_capacity(display_name.len());
    let mut last_dash = false;
    for ch in display_name.chars() {
        if ch.is_ascii_alphanumeric() {
            sanitized.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            sanitized.push('-');
            last_dash = true;
        }
    }
    let trimmed = sanitized.trim_matches('-');
    let base = if trimmed.is_empty() {
        format!("acp-{:08x}", fnv1a_32(display_name.trim()))
    } else {
        trimmed.to_string()
    };
    let mut id = format!("custom-{base}");
    if id.len() > 64 {
        id.truncate(64);
    }
    while id.ends_with('-') {
        id.pop();
    }
    id
}

fn suffixed_instance_id(base: &str, ordinal: usize) -> String {
    if ordinal <= 1 {
        return base.to_string();
    }
    let suffix = format!("-{ordinal}");
    let max_prefix = 64usize.saturating_sub(suffix.len());
    let mut prefix = base.chars().take(max_prefix).collect::<String>();
    while prefix.ends_with('-') && prefix.len() > "custom".len() {
        prefix.pop();
    }
    format!("{prefix}{suffix}")
}

fn instance_matches_custom_target(
    existing: &ProviderInstanceRecord,
    display_name: &str,
    executable: &str,
) -> bool {
    let name_matches = existing
        .config
        .display_name
        .as_deref()
        .is_some_and(|existing_name| existing_name.trim() == display_name);
    let command_matches = existing
        .config
        .driver_config
        .as_ref()
        .and_then(|cfg| cfg.get("command"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|cmd| cmd.trim() == executable);
    existing.config.driver == DriverKind::GenericAcp && name_matches && command_matches
}

async fn resolve_custom_instance_id(
    service: &ProviderService,
    display_name: &str,
    executable: &str,
) -> RuntimeAppResult<(ProviderInstanceId, bool)> {
    let base = slugify_instance_id(display_name);
    for ordinal in 1..=100 {
        let candidate = suffixed_instance_id(&base, ordinal);
        let instance_id = ProviderInstanceId::parse(&candidate)
            .map_err(|error| AppError::Validation(error.to_string()))?;
        match service.get_instance(&instance_id).await {
            Ok(existing) => {
                if instance_matches_custom_target(&existing, display_name, executable) {
                    return Ok((instance_id, true));
                }
            }
            Err(ProviderServiceError::NotFound { .. }) => return Ok((instance_id, false)),
            Err(error) => return Err(AppError::External(error.user_message())),
        }
    }
    Err(AppError::Validation(
        "无法为自定义 ACP 命令生成唯一的实例 ID".to_string(),
    ))
}

/// Registers a user-provided local ACP command (executable + literal args) under
/// its own isolated `DriverKind::Custom(<instance_id>)` runtime ledger row, and
/// creates/updates a `GenericAcp` instance pointing at it via `driver_config.command`.
#[tauri::command]
pub(crate) async fn register_custom_provider_runtime(
    state: State<'_, AppState>,
    params: RegisterCustomProviderRuntimeParams,
) -> RuntimeAppResult<ProviderInstanceView> {
    let executable = params.executable.trim();
    let display_name = params.display_name.trim();
    if executable.is_empty() {
        return Err(AppError::Validation("可执行路径不能为空".to_string()));
    }
    if display_name.is_empty() {
        return Err(AppError::Validation("显示名称不能为空".to_string()));
    }

    let service: std::sync::Arc<ProviderService> = state.provider_service.clone();
    let (instance_id, already_exists) =
        resolve_custom_instance_id(&service, display_name, executable).await?;

    let runtime_driver = runtime_driver_for_agent(instance_id.as_str());
    let registration = CustomRuntimeRegistration {
        executable: executable.to_string(),
        args: params.args.clone(),
        env: Default::default(),
        version: None,
    };
    service
        .register_custom_runtime(&runtime_driver, registration)
        .await
        .map_err(|error| AppError::External(error.user_message()))?;

    let mut config = ProviderInstanceConfig::new(instance_id.clone(), DriverKind::GenericAcp);
    config.display_name = Some(display_name.to_string());
    config.driver_config = Some(serde_json::json!({ "command": executable }));
    config.launch_args = params.args;
    config.auth_method = Some("cli".to_string());

    let record = if already_exists {
        service.update_instance(config, None).await
    } else {
        service.create_instance(config, None).await
    }
    .map_err(|error| AppError::External(error.user_message()))?;

    // Light up the protocol capability matrix through the zero-session `initialize` handshake
    // (#405 AC3) via an ADR-0017 background pipeline so registering a custom ACP command never
    // blocks the Tauri IPC handler on subprocess I/O. Best effort — registration itself has
    // already succeeded.
    spawn_custom_capability_handshake(&state, service, instance_id, display_name);

    Ok(ProviderInstanceView::from_record(record))
}

async fn run_custom_capability_handshake(
    provider: Arc<ProviderService>,
    instance_id: ProviderInstanceId,
    cx: TaskContext,
) -> InfraResult<TaskOutput<serde_json::Value>> {
    let handshake_ok = {
        let mut guard = cx.enter_stage(stages::PROVIDER_PROBE_CONNECT);
        guard.progress(0, Some(1), Some("正在执行零会话协议握手".to_string()));
        match provider.handshake_capabilities(&instance_id).await {
            Ok(snapshot) => {
                guard.record_metric("provider_installed", u64::from(snapshot.installed));
                guard.progress(1, Some(1), Some("协议能力握手完成".to_string()));
                true
            }
            Err(error) => {
                tracing::warn!(
                    action = "providers.custom.capability_handshake_failed",
                    instance_id = %instance_id,
                    error = %error,
                    "the lightweight capability handshake could not light up the matrix"
                );
                guard.progress(
                    1,
                    Some(1),
                    Some(format!("能力握手未完成：{}", error.user_message())),
                );
                false
            }
        }
    };

    if cx.is_cancelled() {
        return Err(InfraError::Cancelled(
            "自定义 ACP 能力握手已取消".to_string(),
        ));
    }

    let snapshot_result = {
        let guard = cx.enter_stage(stages::PROVIDER_RUNTIME_VERIFY);
        guard.progress(0, Some(1), Some("正在同步运行时状态快照".to_string()));
        let snapshot_result = if handshake_ok {
            provider.status_snapshot(&instance_id).await
        } else {
            provider.probe_passive(&instance_id).await
        };
        guard.progress(1, Some(1), Some("运行时状态快照已同步".to_string()));
        snapshot_result
    };

    let summary = match snapshot_result {
        Ok(snapshot) => serde_json::json!({
            "instanceId": snapshot.instance_id.as_str(),
            "state": snapshot.state,
            "available": snapshot.available,
            "handshakeSucceeded": handshake_ok,
        }),
        Err(_) => serde_json::json!({
            "instanceId": instance_id.as_str(),
            "handshakeSucceeded": handshake_ok,
        }),
    };
    let text = if handshake_ok {
        "自定义 ACP 能力握手完成"
    } else {
        "自定义 ACP 已登记（能力握手待重连）"
    };
    Ok(TaskOutput::with_summary(summary, text))
}

fn spawn_custom_capability_handshake(
    state: &AppState,
    provider: Arc<ProviderService>,
    instance_id: ProviderInstanceId,
    display_name: &str,
) {
    let app_service = AppService::from_runtime(&state.runtime);
    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_PROBE_CONNECT, "零会话协议握手")
        .stage(stages::PROVIDER_RUNTIME_VERIFY, "同步能力矩阵")
        .build();
    let spec = TaskSpec::new(
        TaskKind::ProviderOps,
        Some(format!("provider_handshake:{}", instance_id)),
    )
    .with_title(format!("探测自定义 ACP 能力 · {display_name}"))
    .with_conflict_key(format!("provider_probe:{}", instance_id))
    .with_conflict_policy(ConflictPolicy::Coalesce)
    .with_pipeline(pipeline);

    let log_instance_id = instance_id.clone();
    if let Err(error) = app_service.spawn_pipeline_task(spec, move |cx| async move {
        run_custom_capability_handshake(provider, instance_id, cx).await
    }) {
        tracing::warn!(
            action = "providers.custom.capability_handshake_spawn_failed",
            instance_id = %log_instance_id,
            error = %error,
            "failed to spawn background capability handshake pipeline"
        );
    }
}

#[cfg(test)]
#[path = "custom_tests.rs"]
mod tests;
