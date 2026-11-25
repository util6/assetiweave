use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use process_wrap::tokio::ChildWrapper;
use tokio::sync::Mutex as AsyncMutex;

use crate::backend::infrastructure::browser_host::{
    BrowserEngine, BrowserHostError, BrowserInstallation, BrowserLaunchRequest,
};
use crate::backend::infrastructure::host_process::wrap_tokio_command;

/// 一次浏览器进程退出的可观察事实。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserProcessExit {
    pub code: Option<i32>,
    pub success: bool,
}

impl BrowserProcessExit {
    pub fn describe(&self) -> String {
        match self.code {
            Some(code) => format!("exit code {code}"),
            None => "terminated by signal".to_string(),
        }
    }
}

pub type BrowserHostFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, BrowserHostError>> + Send + 'a>>;
/// 进程等待与终止复用同一异步返回形态，避免维护第二份等价别名。
pub type BrowserProcessFuture<'a, T> = BrowserHostFuture<'a, T>;

/// 已拉起的受管浏览器进程：只暴露 CDP 端点、退出信号与可靠的终止能力。
pub trait BrowserProcess: Send + Sync {
    fn pid(&self) -> Option<u32>;

    /// 本次会话的 CDP 端点。拉起后立即返回，端口可达性（Chrome 真正打开 devtools
    /// 端口通常需要数百毫秒到数秒）由调用方/插件自行重试探测。
    fn cdp_endpoint(&self) -> &str;

    /// 是否已观测到进程退出。真实实现仅在 `wait_for_exit` / `terminate` 观测后置位。
    fn has_exited(&self) -> bool;

    /// 等待进程退出；已退出则立即返回缓存的退出事实。
    /// 该信号是“浏览器提前退出 / 用户手动关窗”的唯一可信来源。
    fn wait_for_exit(&self) -> BrowserProcessFuture<'_, BrowserProcessExit>;

    /// 终止进程并等待回收；重复调用幂等。
    fn terminate(&self) -> BrowserProcessFuture<'_, ()>;
}

/// 最外层环境边界接缝。
///
/// 生产实现 [`SystemBrowserHost`] 负责探测本机 Chrome / Edge 并拉起真实进程；
/// 测试注入可编程 Fake 实现即可在不启动真实浏览器、不访问外网的前提下确定性验证
/// 控制面状态机。控制面自身不感知任何站点域名、API 路径或反爬特征。
pub trait BrowserHost: Send + Sync {
    /// 按固定回退顺序返回本机已安装的受管浏览器。
    fn discover_installations(&self) -> BrowserHostFuture<'_, Vec<BrowserInstallation>>;

    /// 探测系统默认浏览器；仅当其为 Chrome / Edge 时返回。
    fn detect_default_engine(&self) -> BrowserHostFuture<'_, Option<BrowserEngine>>;

    /// 拉起受控浏览器进程。
    fn launch(
        &self,
        request: BrowserLaunchRequest,
    ) -> BrowserHostFuture<'_, Arc<dyn BrowserProcess>>;
}

/// 生产实现：本机 Chrome / Edge 探测与真实进程拉起。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemBrowserHost;

impl SystemBrowserHost {
    pub fn new() -> Self {
        Self
    }
}

impl BrowserHost for SystemBrowserHost {
    fn discover_installations(&self) -> BrowserHostFuture<'_, Vec<BrowserInstallation>> {
        Box::pin(async move {
            Ok(crate::backend::infrastructure::browser_host::discovery::discover_host_installations())
        })
    }

    fn detect_default_engine(&self) -> BrowserHostFuture<'_, Option<BrowserEngine>> {
        Box::pin(async move {
            Ok(
                crate::backend::infrastructure::browser_host::discovery::probe_default_engine()
                    .await,
            )
        })
    }

    fn launch(
        &self,
        request: BrowserLaunchRequest,
    ) -> BrowserHostFuture<'_, Arc<dyn BrowserProcess>> {
        Box::pin(async move {
            let endpoint = request.cdp_endpoint();
            let mut command = tokio::process::Command::new(&request.executable);
            command.args(request.arguments());
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());

            let mut wrapped = wrap_tokio_command(command);
            let child = wrapped
                .spawn()
                .map_err(|error| BrowserHostError::launch_failed(error.to_string()))?;
            let pid = child.id();

            Ok(Arc::new(ChromiumProcess {
                endpoint,
                pid,
                child: AsyncMutex::new(Some(child)),
                exit: StdMutex::new(None),
            }) as Arc<dyn BrowserProcess>)
        })
    }
}

const TERMINATE_GRACE: Duration = Duration::from_secs(5);

struct ChromiumProcess {
    endpoint: String,
    pid: Option<u32>,
    /// `None` 表示进程已被回收。
    child: AsyncMutex<Option<Box<dyn ChildWrapper>>>,
    exit: StdMutex<Option<BrowserProcessExit>>,
}

impl ChromiumProcess {
    fn cached_exit(&self) -> Option<BrowserProcessExit> {
        self.exit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn store_exit(&self, exit: BrowserProcessExit) {
        let mut slot = self
            .exit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if slot.is_none() {
            *slot = Some(exit);
        }
    }
}

impl BrowserProcess for ChromiumProcess {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn cdp_endpoint(&self) -> &str {
        &self.endpoint
    }

    fn has_exited(&self) -> bool {
        self.cached_exit().is_some()
    }

    fn wait_for_exit(&self) -> BrowserProcessFuture<'_, BrowserProcessExit> {
        Box::pin(async move {
            if let Some(exit) = self.cached_exit() {
                return Ok(exit);
            }
            let mut slot = self.child.lock().await;
            if let Some(exit) = self.cached_exit() {
                return Ok(exit);
            }
            let Some(child) = slot.as_mut() else {
                return Ok(self.cached_exit().unwrap_or(BrowserProcessExit {
                    code: None,
                    success: false,
                }));
            };
            let status = child.wait().await.map_err(BrowserHostError::io)?;
            let exit = BrowserProcessExit {
                code: status.code(),
                success: status.success(),
            };
            self.store_exit(exit.clone());
            Ok(exit)
        })
    }

    fn terminate(&self) -> BrowserProcessFuture<'_, ()> {
        Box::pin(async move {
            if self.cached_exit().is_some() {
                return Ok(());
            }
            let mut slot = self.child.lock().await;
            let Some(mut child) = slot.take() else {
                return Ok(());
            };
            let _ = child.start_kill();
            match tokio::time::timeout(TERMINATE_GRACE, child.wait()).await {
                Ok(Ok(status)) => {
                    self.store_exit(BrowserProcessExit {
                        code: status.code(),
                        success: status.success(),
                    });
                    Ok(())
                }
                Ok(Err(error)) => Err(BrowserHostError::io(error)),
                Err(_) => Err(BrowserHostError::cancelled(format!(
                    "浏览器进程未在 {} 秒内退出，已交由进程守卫强制回收",
                    TERMINATE_GRACE.as_secs()
                ))),
            }
        })
    }
}

impl std::fmt::Debug for ChromiumProcess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChromiumProcess")
            .field("endpoint", &self.endpoint)
            .field("pid", &self.pid)
            .field("exited", &self.has_exited())
            .finish()
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
