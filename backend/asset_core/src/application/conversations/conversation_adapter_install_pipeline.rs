//! #340：conversation.adapter 市场安装/升级的 ADR-0017 任务流水线。
//!
//! 之前桌面端用 `background_tasks` 自建轨道（私有 `conversation-script-install-
//! task-updated` 事件 + 外部注册任务）。这里改成 `AppService::spawn_pipeline_task`：
//!
//! ```text
//! plugin_download  ──►  plugin_verify  ──►  plugin_cleanup
//! （取制品 + 落库）      （复核已装状态）     （清理暂存遗留）
//! ```
//!
//! - 阶段标识全部用 `stages::*` 常量，禁止裸字符串；
//! - 每个阶段一个 RAII `enter_stage` 守卫，`?` 提前返回也会正确闭环；
//! - `ArtifactInstaller` 的字节级进度经 150ms 节流写入阶段进度，完成帧即时冲刷；
//! - 事件只走统一 `task-updated`（由任务运行时广播），不再有私有轨道。

use crate::backend::application::conversations::service::ConversationsService;
use std::time::{Duration, Instant};

use plugin_manager::{ArtifactProgress, ProgressReporter};

use crate::backend::application::prelude::*;
use crate::backend::domain::ConversationAdapterPackageChangeAction;
use crate::backend::infrastructure::tasks::{
    stages, TaskContext, TaskHandle, TaskKind, TaskOutput, TaskSpec,
};

/// 图片/task 中心的进度刷新节流窗口（ADR-0017 要求 150ms）。
pub(crate) const PROGRESS_THROTTLE: Duration = Duration::from_millis(150);

/// 一次进度 tick 是否应写入阶段进度。
///
/// 完成帧（结构变化）永远即时冲刷；其余 tick 距上次写入不足 [`PROGRESS_THROTTLE`]
/// 时丢弃，避免下载时把任务中心刷爆。
pub(crate) fn progress_tick_is_emittable(
    tick: &ArtifactProgress,
    last_emitted: Option<Instant>,
    now: Instant,
) -> bool {
    if tick.is_complete() {
        return true;
    }
    last_emitted.is_none_or(|last| now.duration_since(last) >= PROGRESS_THROTTLE)
}

impl ConversationsService {
    /// 启动安装/升级流水线，返回强类型任务句柄。
    pub fn start_conversation_adapter_package_pipeline(
        &self,
        params: ConversationAdapterPackageInstallParams,
        action: ConversationAdapterPackageChangeAction,
    ) -> AppResult<TaskHandle<Value>> {
        let action_label = match action {
            ConversationAdapterPackageChangeAction::Install => "install",
            ConversationAdapterPackageChangeAction::Update => "update",
            _ => {
                return Err(AppError::Validation(
                    "conversation adapter package pipeline only handles install and update"
                        .to_string(),
                ))
            }
        };
        let package_id = params.package_id.trim().to_string();
        if package_id.is_empty() {
            return Err(AppError::Validation(
                "conversation adapter package change requires a package id".to_string(),
            ));
        }
        let pipeline = crate::backend::infrastructure::tasks::PipelineDescriptor::builder()
            .stage(stages::PLUGIN_DOWNLOAD, "获取并安装插件制品")
            .stage(stages::PLUGIN_VERIFY, "校验已安装插件")
            .stage(stages::PLUGIN_CLEANUP, "清理插件暂存")
            .build();
        let title = if action_label == "update" {
            format!("升级对话适配器 {package_id}")
        } else {
            format!("安装对话适配器 {package_id}")
        };
        let mut spec = TaskSpec::new(
            TaskKind::ScriptInstall,
            Some(format!("conversation-adapter:{action_label}:{package_id}")),
        )
        .with_pipeline(pipeline)
        .with_title(title)
        .with_conflict_keys(vec![format!("conversation-adapter-package:{package_id}")]);
        spec.detail = serde_json::json!({
            "item_id": package_id,
            "package_id": package_id,
            "action": action_label,
            "version": params.version,
            "catalog_url": params.catalog_url,
            "dry_run": params.dry_run,
        });

        let service = self.clone();
        self.kernel
            .spawn_pipeline_task(spec, move |cx| async move {
                let result = run_package_pipeline(&service, &params, action, &cx)
                    .await
                    .map_err(crate::backend::infrastructure::error::InfraError::external)?;
                let summary = match action {
                    ConversationAdapterPackageChangeAction::Update => {
                        format!("对话适配器 {package_id} 升级完成")
                    }
                    _ => format!("对话适配器 {package_id} 安装完成"),
                };
                Ok(TaskOutput::with_summary(result, summary))
            })
            .map_err(AppError::from)
    }
}

async fn run_package_pipeline(
    service: &ConversationsService,
    params: &ConversationAdapterPackageInstallParams,
    action: ConversationAdapterPackageChangeAction,
    cx: &TaskContext,
) -> AppResult<Value> {
    let package_id = params.package_id.trim().to_string();
    let progress = bridge_progress(cx, stages::PLUGIN_DOWNLOAD);

    // 阶段 1：取制品 + 落库激活（下载/解压/原子替换在 ArtifactInstaller 内部）。
    let result = {
        let mut guard = cx.enter_stage(stages::PLUGIN_DOWNLOAD);
        if cx.is_cancelled() {
            guard.fail("cancelled", "任务已取消", false);
            return Err(AppError::Cancelled(
                "conversation adapter package change cancelled".to_string(),
            ));
        }
        let outcome = match action {
            ConversationAdapterPackageChangeAction::Install => {
                service
                    .install_conversation_adapter_package_with_progress(params.clone(), progress)
                    .await
            }
            ConversationAdapterPackageChangeAction::Update => {
                service
                    .update_conversation_adapter_package_with_progress(params.clone(), progress)
                    .await
            }
            _ => Err(AppError::Validation(
                "conversation adapter package pipeline only handles install and update".to_string(),
            )),
        };
        match &outcome {
            Ok(_) => guard.record_metric("installed", 1),
            Err(error) => guard.fail("install_failed", error.to_string(), true),
        }
        outcome
    };
    let result = result?;

    // 阶段 2：复核已安装状态（旧版本在失败时仍然可运行，这里只读校验）。
    // dry_run 不落库，因此把该阶段显式标记为跳过，避免留下 Pending 孤立状态。
    {
        let mut guard = cx.enter_stage(stages::PLUGIN_VERIFY);
        if params.dry_run {
            guard.skip("dry_run", "dry run does not persist an install");
        } else {
            match service
                .load_conversation_adapter_package(&package_id)
                .await?
            {
                Some(package) if package.runtime_ready => {
                    guard.record_metric("verified", 1);
                }
                Some(_) => {
                    let message = format!("installed package {package_id} is not runtime-ready");
                    guard.fail("verify_failed", message.clone(), false);
                    return Err(AppError::Validation(message));
                }
                None => {
                    let message = format!("installed package {package_id} not found after install");
                    guard.fail("verify_failed", message.clone(), false);
                    return Err(AppError::NotFound(message));
                }
            }
        }
    }

    // 阶段 3：清理中断残留的暂存（ArtifactInstaller 自身的 staging 已在原子提交流程
    // 中回收；这里兜底 `.plugin-incoming-*` 等遗留目录）。
    {
        let mut guard = cx.enter_stage(stages::PLUGIN_CLEANUP);
        let removed = sweep_package_install_leftovers(service, &package_id);
        guard.record_metric("removed_dirs", removed);
    }

    Ok(result)
}

/// 把 `ArtifactInstaller` 的字节进度桥接成阶段进度，150ms 节流、完成帧即时。
fn bridge_progress(cx: &TaskContext, stage_id: &'static str) -> ProgressReporter {
    let runtime = cx.runtime().clone();
    let task_id = cx.task_id().to_string();
    let stage = stage_id.to_string();
    let last = std::sync::Arc::new(std::sync::Mutex::new(None::<Instant>));
    ProgressReporter::from_fn(move |tick: ArtifactProgress| {
        let now = Instant::now();
        let mut last = last.lock().unwrap_or_else(|error| error.into_inner());
        if !progress_tick_is_emittable(&tick, *last, now) {
            return;
        }
        *last = Some(now);
        let note = tick.phase.label().to_string();
        let _ =
            runtime.set_stage_progress(&task_id, &stage, tick.done, Some(tick.total), Some(note));
    })
}

fn sweep_package_install_leftovers(service: &ConversationsService, package_id: &str) -> u64 {
    let versions_dir = service
        .kernel
        .config()
        .conversation_adapter_dir()
        .join("packages")
        .join(package_id)
        .join("versions");
    let Ok(entries) = std::fs::read_dir(&versions_dir) else {
        return 0;
    };
    let mut removed = 0_u64;
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        let is_leftover =
            name.starts_with(".plugin-incoming-") || name.as_ref() == ".plugin-install-staging";
        if is_leftover && std::fs::remove_dir_all(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
#[path = "conversation_adapter_install_pipeline_tests.rs"]
mod tests;
