use std::{
    env,
    ffi::OsString,
    path::Path,
    sync::{Arc, OnceLock},
};
use tokio::sync::{Mutex, OwnedMutexGuard};

const TRACKED_ENV_VARS: [&str; 8] = [
    "HOME",
    "USERPROFILE",
    "ASSETIWEAVE_HOME",
    "ASSETIWEAVE_DB_PATH",
    "ASSETIWEAVE_POLICY_PATH",
    "ASSETIWEAVE_MEMORY_ROOT",
    "ASSETIWEAVE_LOG_DIR",
    "ASSETIWEAVE_AGENT_RUNS_DIR",
];

static PROCESS_ENV_LOCK: OnceLock<Arc<Mutex<()>>> = OnceLock::new();

fn process_env_lock() -> &'static Arc<Mutex<()>> {
    PROCESS_ENV_LOCK.get_or_init(|| Arc::new(Mutex::new(())))
}

/// 进程级测试环境变量隔离守卫。
///
/// 持有全局异步互斥锁直到 `Drop`，并在 `Drop` 执行时仍在持锁状态下还原全部
/// 被跟踪环境变量，确保并发单元测试与 panic 场景下都不会污染宿主环境。
pub struct ScopedTestEnv {
    captured: Vec<(&'static str, Option<OsString>)>,
    // 必须放在最后一个字段，保证 Drop::drop 先执行变量还原再释放互斥锁。
    _guard: OwnedMutexGuard<()>,
}

#[cfg_attr(feature = "test-support", allow(dead_code, clippy::disallowed_methods))]
impl ScopedTestEnv {
    pub async fn acquire() -> Self {
        let guard = Arc::clone(process_env_lock()).lock_owned().await;
        Self::capture_with_guard(guard)
    }

    pub fn acquire_blocking() -> Self {
        let guard = Arc::clone(process_env_lock()).blocking_lock_owned();
        Self::capture_with_guard(guard)
    }

    fn capture_with_guard(guard: OwnedMutexGuard<()>) -> Self {
        super::config::record_initial_host_home_dir();
        let captured = TRACKED_ENV_VARS
            .iter()
            .map(|&key| (key, env::var_os(key)))
            .collect();
        Self {
            captured,
            _guard: guard,
        }
    }

    pub fn set_assetiweave_home(&self, home: &Path) {
        env::set_var("ASSETIWEAVE_HOME", home);
    }

    pub(crate) fn set_var(&self, key: &str, value: impl AsRef<std::ffi::OsStr>) {
        env::set_var(key, value);
    }

    pub(crate) fn clear_assetiweave_vars(&self) {
        for key in [
            "ASSETIWEAVE_HOME",
            "ASSETIWEAVE_DB_PATH",
            "ASSETIWEAVE_POLICY_PATH",
            "ASSETIWEAVE_MEMORY_ROOT",
            "ASSETIWEAVE_LOG_DIR",
            "ASSETIWEAVE_AGENT_RUNS_DIR",
        ] {
            env::remove_var(key);
        }
    }
}

impl Drop for ScopedTestEnv {
    fn drop(&mut self) {
        for (key, value) in self.captured.drain(..) {
            match value {
                Some(value) => env::set_var(key, value),
                None => env::remove_var(key),
            }
        }
    }
}
