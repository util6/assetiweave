//! Engine 命令注册表模块化收口入口
//!
//! 负责定义 Engine 命令元数据、跨领域请求派发调度以及契约 Schema 导出。

#[macro_use]
pub(crate) mod types;
pub(crate) mod dispatch;

pub(crate) mod accounts;
pub(crate) mod agents;
pub(crate) mod catalog;
pub(crate) mod conversations;
pub(crate) mod memory;
pub(crate) mod mounting;
pub(crate) mod system;
mod table;

pub(crate) use dispatch::*;
#[cfg(test)]
pub(crate) use table::is_app_method;
pub(crate) use table::{command_specs, find};
pub(crate) use types::*;

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
