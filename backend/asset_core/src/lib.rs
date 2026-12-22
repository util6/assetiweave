#![cfg_attr(test, allow(clippy::disallowed_methods))]
#[cfg(test)]
extern crate self as asset_core;
pub mod application;
pub mod domain;
pub mod infrastructure;
pub mod store;

#[cfg(test)]
use application::test_asset_service::workbench;
#[cfg(test)]
use application::test_asset_service::{
    accounts_stub as accounts, brand_icons_stub as brand_icons,
    conversations_stub as conversations, current_process_runtime, memory_stub as memory,
    skills_stub as skills, web_bridge_stub as web_bridge, AppHost, AppService, RuntimeRole,
};

// 内部自引用别名，确保 asset_core 内部既有的 crate::backend::... 路径零改动无缝编译通过
pub use self as backend;
