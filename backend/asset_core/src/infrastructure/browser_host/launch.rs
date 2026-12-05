use std::path::PathBuf;

use crate::backend::infrastructure::browser_host::BrowserEngine;

/// 有头接管窗口的默认软超时。
pub const DEFAULT_INTERACTIVE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// 受控生命周期的两种拉起形态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserLaunchMode {
    /// 同账号隔离 Profile 的静默无头实例。
    Headless,
    /// 有头极简窗口（`--app=<target_url>`），用于遇拦截时的人工接管。
    Interactive { target_url: String },
}

impl BrowserLaunchMode {
    pub fn is_headless(&self) -> bool {
        matches!(self, Self::Headless)
    }
}

/// 一次浏览器拉起的完整意图，由控制面填充、由 `BrowserHost` 执行。
///
/// 该结构不含任何站点信息：唯一的站点相关内容是调用方传入的 `target_url`，
/// 控制面只负责原样透传给 `--app=`，不解析域名也不感知接口。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserLaunchRequest {
    pub engine: BrowserEngine,
    pub executable: PathBuf,
    pub profile_dir: PathBuf,
    pub cdp_port: u16,
    pub mode: BrowserLaunchMode,
    pub disk_cache_limit_bytes: u64,
}

impl BrowserLaunchRequest {
    pub fn cdp_endpoint(&self) -> String {
        crate::backend::infrastructure::browser_host::loopback_cdp_endpoint(self.cdp_port)
    }

    /// Chromium 启动参数。顺序固定，便于审计与测试断言。
    pub fn arguments(&self) -> Vec<String> {
        let mut arguments = vec![
            format!("--user-data-dir={}", self.profile_dir.to_string_lossy()),
            "--remote-debugging-address=127.0.0.1".to_string(),
            format!("--remote-debugging-port={}", self.cdp_port),
            format!("--disk-cache-size={}", self.disk_cache_limit_bytes),
            "--no-first-run".to_string(),
            "--no-default-browser-check".to_string(),
            "--disable-background-networking".to_string(),
            "--disable-sync".to_string(),
        ];
        match &self.mode {
            BrowserLaunchMode::Headless => arguments.push("--headless=new".to_string()),
            BrowserLaunchMode::Interactive { target_url } => {
                arguments.push(format!("--app={target_url}"));
            }
        }
        arguments
    }
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
