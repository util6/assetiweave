use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

/// 按账号 ID 键控的异步进程内互斥锁。
///
/// 同一账号的登录、校验、保活与同步在此串行排队（同一时刻仅一个浏览器实例，
/// 避免 Chromium Profile 文件锁冲突与凭据损坏）；不同账号各自独立，可安全并发。
///
/// 锁表以 `Weak` 持有，最后一个持有者释放后条目自动失效，不会随账号长期运行无限膨胀。
#[derive(Debug, Clone, Default)]
pub struct AccountBrowserLocks {
    inner: Arc<Mutex<HashMap<String, Weak<AsyncMutex<()>>>>>,
}

impl AccountBrowserLocks {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn acquire(&self, account_id: &str) -> AccountBrowserGuard {
        let mutex = {
            let mut locks = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match locks.get(account_id).and_then(Weak::upgrade) {
                Some(mutex) => mutex,
                None => {
                    locks.retain(|_, weak| weak.strong_count() > 0);
                    let mutex = Arc::new(AsyncMutex::new(()));
                    locks.insert(account_id.to_string(), Arc::downgrade(&mutex));
                    mutex
                }
            }
        };
        let guard = mutex.clone().lock_owned().await;
        AccountBrowserGuard {
            account_id: account_id.to_string(),
            _guard: guard,
        }
    }
}

/// 账号级串行令牌，drop 时释放该账号的浏览器运行权。
#[derive(Debug)]
pub struct AccountBrowserGuard {
    account_id: String,
    _guard: OwnedMutexGuard<()>,
}

impl AccountBrowserGuard {
    pub fn account_id(&self) -> &str {
        &self.account_id
    }
}

#[cfg(test)]
#[path = "lock_tests.rs"]
mod tests;
