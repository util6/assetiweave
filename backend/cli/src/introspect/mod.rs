//! `--help-all` 一跳自省引擎。
//!
//! 设计要点：
//! - **前置拦截**：在 `CliArgs::parse()` 与 `CliService::bootstrap()` 之前识别
//!   `--help-all`（只看 `--` 之前的参数），因此绝不会初始化 SQLite、不会校验
//!   业务必填参数，执行完以退出码 0 结束；
//! - **零副作用**：只读 `clap` 编译期命令树 + 内嵌 Affordance Markdown；
//! - **两层合并**：`spec`（语法事实层）+ `affordance`（语义增强层）；
//! - **分级展开**：顶层 L0 全景导航，域 / 子树递归展开全部叶子。

mod render;
mod runner;
mod spec;

pub use runner::{maybe_run, run_root};

#[cfg(test)]
#[path = "spec_tests.rs"]
mod spec_tests;
