//! 纯横切内核 `asset_core`（ADR-0029 T14 收口）。
//!
//! 仅允许声明以下 8 个纯横切内核模块，严禁任何历史 `backend` 别名、
//! 旧四层空壳（application/domain/store/infrastructure）与 glob 兼容重导出。
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod contracts;
pub mod db;
pub mod events;
pub mod extensions;
pub mod host;
pub mod maintenance;
pub mod runtime;
pub mod tasks;
