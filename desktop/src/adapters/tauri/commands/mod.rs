//! Tauri Command 暴露层与 IPC 调用适配模块
//!
//! 该模块包含了所有前端通过 `invoke('plugin:assetiweave|...')` 调用的 Tauri Command 函数实现。
//! 包含应用配置、数据源管理、资产挂载、会话同步与翻译、Memory 以及 CLI 安装等 IPC 交互逻辑。

#[macro_use]
pub(crate) mod accounts;
#[macro_use]
pub(crate) mod agents;
#[macro_use]
pub(crate) mod catalog;
#[macro_use]
pub(crate) mod conversations;
#[macro_use]
pub(crate) mod memory;
#[macro_use]
pub(crate) mod mounting;
#[macro_use]
pub(crate) mod providers;
#[macro_use]
pub(crate) mod system;
mod handler;

pub(crate) use self::accounts::*;
pub(crate) use self::agents::*;
pub(crate) use self::catalog::*;
pub(crate) use self::conversations::*;
pub(crate) use self::memory::*;
pub(crate) use self::mounting::*;
pub(crate) use self::providers::*;
pub(crate) use self::system::*;
pub(crate) use handler::command_handler;

#[cfg(test)]
#[path = "baseline_tests.rs"]
mod baseline_tests;
