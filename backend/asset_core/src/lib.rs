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
    accounts_stub as accounts, brand_icons_stub as brand_icons, current_process_runtime,
    skills_stub as skills, AppHost, AppService, RuntimeRole, web_bridge_stub as web_bridge,
};

// 内部自引用别名，确保 asset_core 内部既有的 crate::backend::... 路径零改动无缝编译通过
pub use self as backend;
