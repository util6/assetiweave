//! 站点无关的浏览器托管控制面与最外层 [`BrowserHost`] 接缝。
//!
//! 设计红线：
//! - 不感知任何站点域名、API 路径、Cookie 键名或反爬 DOM 特征，站点逻辑全部留在外部
//!   JS 插件包中；
//! - 唯一新增的环境边界是 [`BrowserHost`] 接缝，测试注入 Fake 实现即可在不启动真实
//!   Chrome/Edge、不访问外网的前提下确定性验证全部状态机；
//! - 账号级互斥、隔离 Profile 与动态 CDP 端口保证多账号可并发、同账号严格串行。
//!
//! 本模块只提供能力，不承载任务编排：登录/同步任务的阶段化、资源域准入与统一
//! `task-updated` 事件由上层编排（`AppService::spawn_pipeline_task`）负责。

use std::path::PathBuf;

use crate::backend::infrastructure::path_utils::app_home_dir;
use crate::backend::infrastructure::InfraResult;

mod discovery;
mod engine;
mod error;
mod host;
mod launch;
mod lock;
mod port;
mod profile;
mod session;

pub use engine::{
    select_new_session_browser, BrowserEngine, BrowserInstallation, BrowserSelectionSource,
    LockedBrowserEngine, ResolvedBrowser,
};
pub use error::BrowserHostError;
pub use host::{
    BrowserHost, BrowserHostFuture, BrowserProcess, BrowserProcessExit, BrowserProcessFuture,
    SystemBrowserHost,
};
pub use launch::{BrowserLaunchMode, BrowserLaunchRequest, DEFAULT_INTERACTIVE_TIMEOUT};
pub use lock::{AccountBrowserGuard, AccountBrowserLocks};
pub use port::{loopback_cdp_endpoint, CdpPortAllocator, CdpPortLease};
pub use profile::{sanitize_account_segment, BrowserProfileLayout, DEFAULT_DISK_CACHE_LIMIT_BYTES};
pub use session::{
    BrowserSession, BrowserSessionRuntime, InteractiveBrowserSession, InteractiveCloseOutcome,
};

/// 生产环境的账号隔离 Profile 根目录：`<app home>/web-profiles`，
/// 默认即 `~/.assetiweave/web-profiles`。
///
/// 统一走 [`app_home_dir`]（路径单一事实源），`ASSETIWEAVE_HOME` 与便携部署自动生效。
pub fn default_profiles_root() -> InfraResult<PathBuf> {
    Ok(app_home_dir()?.join("web-profiles"))
}

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "browser_host_tests.rs"]
mod tests;
