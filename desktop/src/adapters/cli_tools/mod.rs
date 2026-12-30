//! CLI 工具包集成、原子二进制同步与 PATH 管理模块（ADR-0032）。
//!
//! 负责检查桌面应用随包附带的 `aiwc(.exe)` 状态、以文件锁与 SHA256 比对
//! 将真实可执行文件原子同步至用户固定目录，并维护跨平台用户 PATH 与托管元数据。

mod installer;
#[cfg(not(windows))]
mod unix;
#[cfg(windows)]
mod windows;

pub(crate) use installer::{install, status, sync_on_startup, CliToolsStatus};
