use std::collections::HashSet;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::{Arc, Mutex};

use crate::backend::infrastructure::browser_host::BrowserHostError;

const PORT_ALLOCATION_ATTEMPTS: usize = 16;

/// 本地 CDP 端点的唯一格式化入口，避免端口到 URL 的拼接规则散落多处。
pub fn loopback_cdp_endpoint(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// 本地动态 CDP 调试端口分配器。
///
/// 每次分配向内核申请一个 `127.0.0.1:0` 临时端口，并在进程内登记占位，
/// 保证同时存活的多个账号实例不会拿到同一个端口（彻底消除固定 `9222` 冲突）。
/// 端口随 [`CdpPortLease`] 释放而回收。
#[derive(Debug, Clone)]
pub struct CdpPortAllocator {
    active: Arc<Mutex<HashSet<u16>>>,
}

impl CdpPortAllocator {
    pub fn new() -> Self {
        Self {
            active: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub fn allocate(&self) -> Result<CdpPortLease, BrowserHostError> {
        for _ in 0..PORT_ALLOCATION_ATTEMPTS {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .map_err(|error| BrowserHostError::port_unavailable(error.to_string()))?;
            let port = listener
                .local_addr()
                .map_err(|error| BrowserHostError::port_unavailable(error.to_string()))?
                .port();
            // 立刻释放监听，让浏览器进程可以独占该端口。
            drop(listener);

            let mut active = self
                .active
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if active.insert(port) {
                return Ok(CdpPortLease {
                    port,
                    active: Arc::clone(&self.active),
                });
            }
        }
        Err(BrowserHostError::port_unavailable(format!(
            "连续 {PORT_ALLOCATION_ATTEMPTS} 次未能取得与其他活跃实例互不冲突的本地端口"
        )))
    }

    #[cfg(test)]
    pub(crate) fn active_count(&self) -> usize {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }
}

impl Default for CdpPortAllocator {
    fn default() -> Self {
        Self::new()
    }
}

/// 一次会话对 CDP 端口的占用，drop 时归还。
#[derive(Debug)]
pub struct CdpPortLease {
    port: u16,
    active: Arc<Mutex<HashSet<u16>>>,
}

impl CdpPortLease {
    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn endpoint(&self) -> String {
        loopback_cdp_endpoint(self.port)
    }
}

impl Drop for CdpPortLease {
    fn drop(&mut self) {
        self.active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.port);
    }
}

#[cfg(test)]
#[path = "port_tests.rs"]
mod tests;
