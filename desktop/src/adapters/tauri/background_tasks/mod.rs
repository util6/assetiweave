//! Tauri 后台异步长任务管理与状态推送模块
//!
//! 支持会话同步、扫描索引、备份导入导出以及脚本安装卸载在内的异步后台任务注册、取消控制、状态快照与事件广播。

#[macro_use]
mod projection;
pub(crate) mod catalog;
pub(crate) mod conversations;
pub(crate) mod git_source_pull;
pub(crate) mod mounting;
mod registry;

pub(crate) use catalog::*;
pub(crate) use conversations::*;
pub(crate) use git_source_pull::*;
pub(crate) use mounting::*;
pub(crate) use projection::{
    background_task_status, dedupe_non_empty, extension_lifecycle_key, runtime_error_message,
    BackgroundTaskProjection, BackgroundTaskStatus,
};
pub(crate) use registry::BackgroundTaskRegistry;
pub(in crate::adapters::tauri::background_tasks) use registry::ProjectionRegistrationMeta;

#[cfg(test)]
#[path = "background_tasks_tests.rs"]
mod tests;
