//! Engine 命令注册表：Conversations 领域聚合入口

pub(crate) mod adapters;
pub(crate) mod packages;
pub(crate) mod search;
pub(crate) mod sessions;
mod table;

pub(super) use table::COMMANDS;
