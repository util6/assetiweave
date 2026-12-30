//! 输出层：`core` 双模式契约 + `kit` 通用终端构建件 + `legacy` 过渡适配层。
//!
//! `views` 承载已迁入新契约的命令视图；`legacy` / `legacy_tables` 承载尚未迁移的
//! 存量命令，由现有 CLI 集成测试逐字节守护，分批清偿。

pub mod account;
pub mod conversation;
pub mod conversation_sessions;
pub mod core;
pub mod kit;
pub mod legacy;
mod legacy_tables;
pub mod memory;
mod views;

pub use account::*;
pub use conversation::*;
pub use conversation_sessions::*;
pub use core::{CommandOutput, OutputRenderer};
pub use legacy::{
    render_compact_json_value, render_compact_ok_json, render_generic, render_json_value,
    render_ok_json,
};
pub use legacy_tables::{render_assets, render_builtin_skills, render_doctor, render_sources};
pub use memory::*;
