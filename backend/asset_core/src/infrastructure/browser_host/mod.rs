//! 站点无关的浏览器托管控制面与最外层 [`BrowserHost`] 接缝。
//!
//! 设计红线：
//! - 不感知任何站点域名、API 路径、Cookie 键名或反爬 DOM 特征，站点逻辑全部留在外部
//!   JS 插件包中；
//! - 唯一新增的环境边界是 [`BrowserHost`] 接缝，测试注入 Fake 实现即可在不启动真实
//!   Chrome/Edge、不访问外网的前提下确定性验证全部状态机；
//! - 账号级互斥、隔离 Profile 与动态 CDP 端口保证多账号可并发、同账号严格串行。

use std::path::PathBuf;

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
    resolve_browser, BrowserEngine, BrowserInstallation, BrowserSelectionSource,
    LockedBrowserEngine, ResolvedBrowser,
};
pub use error::BrowserHostError;
pub use host::{
    BrowserHost, BrowserHostFuture, BrowserProcess, BrowserProcessExit, BrowserProcessFuture,
    SystemBrowserHost,
};
pub use launch::{BrowserLaunchMode, BrowserLaunchRequest, DEFAULT_INTERACTIVE_TIMEOUT};
pub use lock::{AccountBrowserGuard, AccountBrowserLocks};
pub use port::{CdpPortAllocator, CdpPortLease};
pub use profile::{sanitize_account_segment, BrowserProfileLayout, DEFAULT_DISK_CACHE_LIMIT_BYTES};
pub use session::{
    BrowserSession, BrowserSessionRuntime, InteractiveBrowserSession, InteractiveCloseOutcome,
};

/// 生产环境的账号隔离 Profile 根目录：`~/.assetiweave/web-profiles`。
///
/// 支持 `ASSETIWEAVE_HOME` 覆盖，便于便携部署与测试隔离。
pub fn default_profiles_root() -> PathBuf {
    if let Some(home) = std::env::var_os("ASSETIWEAVE_HOME") {
        let home = PathBuf::from(home);
        if !home.as_os_str().is_empty() {
            return home.join("web-profiles");
        }
    }
    dirs::home_dir()
        .map(|home| home.join(".assetiweave").join("web-profiles"))
        .unwrap_or_else(|| {
            std::env::temp_dir()
                .join(".assetiweave")
                .join("web-profiles")
        })
}

#[cfg(test)]
pub(crate) mod test_support;

#[cfg(test)]
#[path = "browser_host_tests.rs"]
mod tests;
