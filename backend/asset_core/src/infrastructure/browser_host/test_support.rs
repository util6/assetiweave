#![allow(dead_code)]

//! 测试替身：可编程 Fake `BrowserHost` / `BrowserProcess` 与临时目录守卫。
//!
//! 全部测试经由该接缝驱动控制面状态机，不启动真实 Chrome/Edge，也不访问外网。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::backend::infrastructure::browser_host::{
    BrowserEngine, BrowserHost, BrowserHostError, BrowserHostFuture, BrowserInstallation,
    BrowserLaunchRequest, BrowserProcess, BrowserProcessExit, BrowserProcessFuture,
    LockedBrowserEngine,
};

/// 临时 Profile 根目录，drop 时递归清理。
pub struct TestDir {
    path: PathBuf,
}

impl TestDir {
    pub fn new(tag: &str) -> Self {
        Self {
            path: std::env::temp_dir().join(format!(
                "assetiweave-browser-{tag}-{}",
                uuid::Uuid::new_v4()
            )),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub fn installation(engine: BrowserEngine) -> BrowserInstallation {
    BrowserInstallation::new(
        engine,
        PathBuf::from(format!("/fake/{}", engine.as_str())),
        format!("~/fake/{}", engine.as_str()),
    )
}

/// 在临时目录里落一份真实可执行的假二进制，用于验证“锁定路径逐字复用”。
pub fn locked_executable(dir: &TestDir, engine: BrowserEngine) -> (LockedBrowserEngine, PathBuf) {
    let bin_dir = dir.path().join("bin");
    std::fs::create_dir_all(&bin_dir).expect("创建测试二进制目录失败");
    let path = bin_dir.join(format!("{}-browser", engine.as_str()));
    std::fs::write(&path, b"#!/bin/sh\nexit 0\n").expect("写入测试二进制失败");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .expect("设置可执行位失败");
    }
    let stored_path =
        crate::backend::infrastructure::path_utils::normalize_std_path_for_storage(&path)
            .expect("归一化锁定路径失败");
    (LockedBrowserEngine::new(engine, stored_path), path)
}

pub struct FakeBrowserHost {
    state: Mutex<FakeState>,
}

struct FakeState {
    installations: Vec<BrowserInstallation>,
    default_engine: Option<BrowserEngine>,
    launches: Vec<BrowserLaunchRequest>,
    processes: Vec<Arc<FakeBrowserProcess>>,
    launch_error: Option<BrowserHostError>,
    exit_on_launch: bool,
}

impl FakeBrowserHost {
    pub fn new(installations: Vec<BrowserInstallation>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(FakeState {
                installations,
                default_engine: None,
                launches: Vec::new(),
                processes: Vec::new(),
                launch_error: None,
                exit_on_launch: false,
            }),
        })
    }

    pub fn with_default_engine(self: &Arc<Self>, engine: BrowserEngine) -> Arc<Self> {
        self.set_default_engine(Some(engine));
        Arc::clone(self)
    }

    pub fn set_default_engine(&self, engine: Option<BrowserEngine>) {
        self.with_state(|state| state.default_engine = engine);
    }

    pub fn set_installations(&self, installations: Vec<BrowserInstallation>) {
        self.with_state(|state| state.installations = installations);
    }

    pub fn fail_next_launch(&self, error: BrowserHostError) {
        self.with_state(|state| state.launch_error = Some(error));
    }

    pub fn exit_on_launch(&self) {
        self.with_state(|state| state.exit_on_launch = true);
    }

    pub fn launch_count(&self) -> usize {
        self.with_state(|state| state.launches.len())
    }

    pub fn launches(&self) -> Vec<BrowserLaunchRequest> {
        self.with_state(|state| state.launches.clone())
    }

    pub fn last_launch(&self) -> BrowserLaunchRequest {
        self.with_state(|state| {
            state
                .launches
                .last()
                .cloned()
                .expect("fake host 尚未收到任何拉起请求")
        })
    }

    pub fn last_process(&self) -> Arc<FakeBrowserProcess> {
        self.with_state(|state| {
            state
                .processes
                .last()
                .cloned()
                .expect("fake host 尚未拉起任何进程")
        })
    }

    fn with_state<T>(&self, project: impl FnOnce(&mut FakeState) -> T) -> T {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        project(&mut state)
    }
}

impl BrowserHost for FakeBrowserHost {
    fn discover_installations(&self) -> BrowserHostFuture<'_, Vec<BrowserInstallation>> {
        Box::pin(async move { Ok(self.with_state(|state| state.installations.clone())) })
    }

    fn detect_default_engine(&self) -> BrowserHostFuture<'_, Option<BrowserEngine>> {
        Box::pin(async move { Ok(self.with_state(|state| state.default_engine)) })
    }

    fn launch(
        &self,
        request: BrowserLaunchRequest,
    ) -> BrowserHostFuture<'_, Arc<dyn BrowserProcess>> {
        Box::pin(async move {
            let endpoint = request.cdp_endpoint();
            self.with_state(|state| {
                if let Some(error) = state.launch_error.take() {
                    return Err(error);
                }
                let process = FakeBrowserProcess::new(endpoint);
                if state.exit_on_launch {
                    process.simulate_exit(1, false);
                }
                state.launches.push(request);
                state.processes.push(Arc::clone(&process));
                Ok(process as Arc<dyn BrowserProcess>)
            })
        })
    }
}

pub struct FakeBrowserProcess {
    endpoint: String,
    exit: watch::Sender<Option<BrowserProcessExit>>,
    terminate_calls: AtomicUsize,
    terminate_delay: Mutex<Option<std::time::Duration>>,
}

impl FakeBrowserProcess {
    fn new(endpoint: String) -> Arc<Self> {
        let (exit, _receiver) = watch::channel(None);
        Arc::new(Self {
            endpoint,
            exit,
            terminate_calls: AtomicUsize::new(0),
            terminate_delay: Mutex::new(None),
        })
    }

    /// 模拟用户手动关闭窗口（浏览器进程自行退出）。
    pub fn simulate_user_closed(&self) {
        self.simulate_exit(0, true);
    }

    pub fn simulate_exit(&self, code: i32, success: bool) {
        self.exit.send_replace(Some(BrowserProcessExit {
            code: Some(code),
            success,
        }));
    }

    pub fn set_terminate_delay(&self, delay: std::time::Duration) {
        *self
            .terminate_delay
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(delay);
    }

    pub fn terminate_calls(&self) -> usize {
        self.terminate_calls.load(Ordering::SeqCst)
    }
}

impl BrowserProcess for FakeBrowserProcess {
    fn pid(&self) -> Option<u32> {
        Some(4242)
    }

    fn cdp_endpoint(&self) -> &str {
        &self.endpoint
    }

    fn has_exited(&self) -> bool {
        self.exit.borrow().is_some()
    }

    fn wait_for_exit(&self) -> BrowserProcessFuture<'_, BrowserProcessExit> {
        Box::pin(async move {
            let mut receiver = self.exit.subscribe();
            if let Some(exit) = receiver.borrow_and_update().clone() {
                return Ok(exit);
            }
            loop {
                if receiver.changed().await.is_err() {
                    return Err(BrowserHostError::cancelled("fake 进程退出通道已关闭"));
                }
                if let Some(exit) = receiver.borrow_and_update().clone() {
                    return Ok(exit);
                }
            }
        })
    }

    fn terminate(&self) -> BrowserProcessFuture<'_, ()> {
        Box::pin(async move {
            let delay = *self
                .terminate_delay
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(delay) = delay {
                tokio::time::sleep(delay).await;
            }
            self.terminate_calls.fetch_add(1, Ordering::SeqCst);
            self.exit.send_replace(Some(BrowserProcessExit {
                code: None,
                success: false,
            }));
            Ok(())
        })
    }
}
