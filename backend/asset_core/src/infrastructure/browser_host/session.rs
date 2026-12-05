use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::backend::infrastructure::browser_host::{
    AccountBrowserGuard, AccountBrowserLocks, BrowserEngine, BrowserHost, BrowserHostError,
    BrowserInstallation, BrowserLaunchMode, BrowserLaunchRequest, BrowserProcess,
    BrowserProcessExit, BrowserProfileLayout, BrowserSelectionSource, CdpPortAllocator,
    CdpPortLease, LockedBrowserEngine, ResolvedBrowser, DEFAULT_DISK_CACHE_LIMIT_BYTES,
    DEFAULT_INTERACTIVE_TIMEOUT,
};

/// 有头接管窗口的终态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractiveCloseOutcome {
    /// 插件已在窗口内完成，调用方主动结束接管。
    Completed,
    /// 用户手动关闭窗口，视为跳过该账号。
    UserClosed,
    /// 软超时，未在窗口内完成。
    TimedOut,
}

impl InteractiveCloseOutcome {
    /// 是否属于“用户取消 / 跳过”语义（含用户关窗与超时）。
    pub fn is_skipped(self) -> bool {
        !matches!(self, Self::Completed)
    }
}

/// 站点无关的浏览器托管控制面。
///
/// 负责账号级互斥、隔离 Profile、动态端口、内核锁定解析与受控生命周期；
/// 不感知任何站点域名、API 路径或反爬特征。所有环境交互都经由 [`BrowserHost`] 接缝，
/// 因此可用 Fake 实现在不启动真实浏览器的前提下确定性验证全部状态机。
///
/// 账号互斥与端口占位都是**进程内单例语义**：生产环境必须由 `AppService` 持有唯一实例，
/// 重复构造会各自持锁，从而失去跨实例的串行保证。
pub struct BrowserSessionRuntime {
    host: Arc<dyn BrowserHost>,
    profiles: BrowserProfileLayout,
    locks: AccountBrowserLocks,
    ports: CdpPortAllocator,
    interactive_timeout: Duration,
    disk_cache_limit_bytes: u64,
}

impl BrowserSessionRuntime {
    pub fn new(host: Arc<dyn BrowserHost>, profiles_root: impl Into<PathBuf>) -> Self {
        Self {
            host,
            profiles: BrowserProfileLayout::new(profiles_root),
            locks: AccountBrowserLocks::new(),
            ports: CdpPortAllocator::new(),
            interactive_timeout: DEFAULT_INTERACTIVE_TIMEOUT,
            disk_cache_limit_bytes: DEFAULT_DISK_CACHE_LIMIT_BYTES,
        }
    }

    pub fn with_interactive_timeout(mut self, timeout: Duration) -> Self {
        self.interactive_timeout = timeout;
        self
    }

    pub fn with_disk_cache_limit(mut self, bytes: u64) -> Self {
        self.disk_cache_limit_bytes = bytes;
        self
    }

    pub fn profiles_root(&self) -> &Path {
        self.profiles.root()
    }

    pub fn interactive_timeout(&self) -> Duration {
        self.interactive_timeout
    }

    /// 解析本次会话实际使用的浏览器内核：账号锁定优先，其次系统默认，最后固定回退。
    ///
    /// 锁定账号只校验并使用创建时记录的二进制路径，不再探测系统默认浏览器，
    /// 因此系统默认切换不会让任何已创建账号掉登录；锁定二进制已卸载则返回结构化错误。
    pub async fn resolve_browser(
        &self,
        locked: Option<&LockedBrowserEngine>,
    ) -> Result<ResolvedBrowser, BrowserHostError> {
        if let Some(locked) = locked {
            return Ok(ResolvedBrowser {
                installation:
                    crate::backend::infrastructure::browser_host::discovery::resolve_locked_browser(
                        locked,
                    )?,
                source: BrowserSelectionSource::Locked,
            });
        }
        let installed: Vec<BrowserInstallation> = self.host.discover_installations().await?;
        let default_engine = self.host.detect_default_engine().await?;
        crate::backend::infrastructure::browser_host::select_new_session_browser(
            default_engine,
            &installed,
        )
    }

    /// 查找指定浏览器内核在当前宿主机上的可用安装项（用于导入建号时锁定目标内核与可执行路径）。
    pub async fn resolve_installation_for_engine(
        &self,
        engine: BrowserEngine,
    ) -> Result<Option<BrowserInstallation>, BrowserHostError> {
        let installed = self.host.discover_installations().await?;
        Ok(installed.into_iter().find(|item| item.engine == engine))
    }

    /// 拉起静默无头实例（`--headless=new`）。
    ///
    /// 返回的 [`BrowserSession`] 持有该账号的浏览器运行权与端口占用，直到显式 `close`
    /// 或 drop。同一账号的并发请求在此按互斥锁串行等待。
    pub async fn open_headless(
        &self,
        account_id: &str,
        locked: Option<&LockedBrowserEngine>,
    ) -> Result<BrowserSession, BrowserHostError> {
        let core = self
            .launch(account_id, locked, BrowserLaunchMode::Headless)
            .await?;
        Ok(BrowserSession { core })
    }

    /// 拉起有头极简窗口（`--app=<target_url>`）用于人工接管。
    ///
    /// 软超时从窗口拉起时刻起算，并在 [`InteractiveBrowserSession::wait_for_close`]
    /// 等待期间强制生效；调用方必须等待该方法才能获得超时与关窗语义。
    pub async fn open_interactive(
        &self,
        account_id: &str,
        target_url: &str,
        locked: Option<&LockedBrowserEngine>,
    ) -> Result<InteractiveBrowserSession, BrowserHostError> {
        if target_url.trim().is_empty() {
            return Err(BrowserHostError::invalid_request(
                "有头接管窗口必须提供目标 URL",
            ));
        }
        let deadline = tokio::time::Instant::now() + self.interactive_timeout;
        let core = self
            .launch(
                account_id,
                locked,
                BrowserLaunchMode::Interactive {
                    target_url: target_url.to_string(),
                },
            )
            .await?;
        Ok(InteractiveBrowserSession { core, deadline })
    }

    async fn launch(
        &self,
        account_id: &str,
        locked: Option<&LockedBrowserEngine>,
        mode: BrowserLaunchMode,
    ) -> Result<SessionCore, BrowserHostError> {
        let account_guard = self.locks.acquire(account_id).await;
        let resolved = self.resolve_browser(locked).await?;
        let profile_dir = self.profiles.ensure_account_dir(account_id)?;
        let port_lease = self.ports.allocate()?;
        let request = BrowserLaunchRequest {
            engine: resolved.installation.engine,
            executable: resolved.installation.executable.clone(),
            profile_dir: profile_dir.clone(),
            cdp_port: port_lease.port(),
            mode,
            disk_cache_limit_bytes: self.disk_cache_limit_bytes,
        };
        let process = self.host.launch(request).await?;
        Ok(SessionCore {
            account_id: account_id.to_string(),
            resolved,
            profile_dir,
            process,
            lifetime: Some(SessionLifetime {
                _account_guard: account_guard,
                _port_lease: port_lease,
            }),
        })
    }
}

struct SessionCore {
    account_id: String,
    resolved: ResolvedBrowser,
    profile_dir: PathBuf,
    process: Arc<dyn BrowserProcess>,
    /// 账号运行权与端口占位：必须活到进程真正退出之后，否则会留下
    /// “旧实例仍在关停、新实例已抢占同一 Profile/端口”的窗口。
    lifetime: Option<SessionLifetime>,
}

struct SessionLifetime {
    _account_guard: AccountBrowserGuard,
    _port_lease: CdpPortLease,
}

impl SessionCore {
    fn engine(&self) -> BrowserEngine {
        self.resolved.engine()
    }

    fn selection(&self) -> BrowserSelectionSource {
        self.resolved.source
    }

    /// 终止进程并等待回收；已退出则幂等返回。账号锁与端口占用随会话 drop 释放。
    async fn shutdown(&self) -> Result<(), BrowserHostError> {
        if self.process.has_exited() {
            return Ok(());
        }
        self.process.terminate().await
    }
}

impl Drop for SessionCore {
    fn drop(&mut self) {
        let lifetime = self.lifetime.take();
        if self.process.has_exited() {
            return;
        }
        let process = Arc::clone(&self.process);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                // 账号锁与端口占位随 lifetime 一起搬进清理任务：进程真正退出后才释放，
                // 保证同一账号不会出现新旧实例并存的 Profile 文件锁竞争窗口。
                handle.spawn(async move {
                    let _ = process.terminate().await;
                    drop(lifetime);
                });
            }
            Err(_) => {
                tracing::warn!(
                    account_id = %self.account_id,
                    "浏览器会话在无异步运行时上下文中释放，依赖进程守卫回收子进程"
                );
                drop(lifetime);
            }
        }
    }
}

/// 一次静默无头会话。
pub struct BrowserSession {
    core: SessionCore,
}

impl BrowserSession {
    pub fn account_id(&self) -> &str {
        &self.core.account_id
    }

    pub fn engine(&self) -> BrowserEngine {
        self.core.engine()
    }

    pub fn selection(&self) -> BrowserSelectionSource {
        self.core.selection()
    }

    pub fn executable(&self) -> &Path {
        &self.core.resolved.installation.executable
    }

    pub fn profile_dir(&self) -> &Path {
        &self.core.profile_dir
    }

    pub fn cdp_endpoint(&self) -> &str {
        self.core.process.cdp_endpoint()
    }

    pub fn has_exited(&self) -> bool {
        self.core.process.has_exited()
    }

    /// 监听浏览器进程提前退出（崩溃或外部关闭）的可信信号。
    pub async fn wait_for_exit(&self) -> Result<BrowserProcessExit, BrowserHostError> {
        self.core.process.wait_for_exit().await
    }

    /// 结束本次会话：终止进程并释放账号锁与端口占用。
    pub async fn close(self) -> Result<(), BrowserHostError> {
        self.core.shutdown().await
    }
}

/// 一次有头接管会话。
pub struct InteractiveBrowserSession {
    core: SessionCore,
    deadline: tokio::time::Instant,
}

impl InteractiveBrowserSession {
    pub fn account_id(&self) -> &str {
        &self.core.account_id
    }

    pub fn engine(&self) -> BrowserEngine {
        self.core.engine()
    }

    pub fn executable(&self) -> &Path {
        &self.core.resolved.installation.executable
    }

    pub fn profile_dir(&self) -> &Path {
        &self.core.profile_dir
    }

    pub fn cdp_endpoint(&self) -> &str {
        self.core.process.cdp_endpoint()
    }

    /// 等待接管窗口结束并完成清理。
    ///
    /// - `finish` 被取消：插件已在窗口内完成，窗口由控制面关闭 → [`InteractiveCloseOutcome::Completed`]
    /// - 浏览器进程自行退出（用户手动关窗）→ [`InteractiveCloseOutcome::UserClosed`]
    /// - 超过软超时（默认 3 分钟）→ [`InteractiveCloseOutcome::TimedOut`]
    ///
    /// 三种路径都会终止并回收进程、释放账号锁与端口占用。完成信号优先于关窗/超时判定：
    /// 插件已跑完的成果不应因为用户同时关窗而被丢弃。
    pub async fn wait_for_close(
        self,
        finish: Option<&CancellationToken>,
    ) -> Result<InteractiveCloseOutcome, BrowserHostError> {
        let outcome = {
            let mut exit = self.core.process.wait_for_exit();
            tokio::select! {
                biased;
                _ = wait_for_finish(finish) => InteractiveCloseOutcome::Completed,
                result = &mut exit => {
                    result?;
                    InteractiveCloseOutcome::UserClosed
                }
                _ = tokio::time::sleep_until(self.deadline) => InteractiveCloseOutcome::TimedOut,
            }
        };
        self.core.shutdown().await?;
        Ok(outcome)
    }
}

async fn wait_for_finish(token: Option<&CancellationToken>) {
    match token {
        Some(token) => token.cancelled().await,
        None => std::future::pending::<()>().await,
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
