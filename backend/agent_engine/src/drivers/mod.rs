//! Wave 1 Driver 模块入口预留。
//!
//! 为 S02 (generic_acp)、S03 (antigravity)、S04 (codex / claude) 预留独立命名空间，
//! 避免四路并行开发在 `drivers/mod.rs` 产生合并冲突。

pub mod antigravity;
pub mod builtin;
pub mod claude;
pub mod codebuddy;
pub mod codex;
pub mod direct_http;
pub mod generic_acp;
pub mod opencode;
