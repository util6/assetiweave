use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::backend::infrastructure::browser_host::BrowserHostError;

/// 受管浏览器内核。
///
/// 刻意只覆盖 Chrome 与 Edge：两者共享 Chromium 启动契约（`--headless=new`、
/// `--app=`、`--remote-debugging-port`），其余浏览器不在本控制面承诺范围内。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserEngine {
    Chrome,
    Edge,
}

impl BrowserEngine {
    /// 固定回退顺序：系统默认浏览器不是 Chrome / Edge 时按此顺序取第一个已安装者。
    pub const FALLBACK_ORDER: [Self; 2] = [Self::Chrome, Self::Edge];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
        }
    }

    /// 解析持久化值、系统默认浏览器标识（macOS bundle id / Windows ProgId / Linux desktop entry）。
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "chrome" | "google-chrome" | "google chrome" | "com.google.chrome" | "chromehtml" => {
                Some(Self::Chrome)
            }
            "edge"
            | "msedge"
            | "microsoft-edge"
            | "microsoft edge"
            | "com.microsoft.edgemac"
            | "msedgehtm" => Some(Self::Edge),
            _ => None,
        }
    }
}

impl fmt::Display for BrowserEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 本机探测到的一次浏览器安装。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserInstallation {
    pub engine: BrowserEngine,
    /// 宿主机真实可执行文件路径，仅用于本次拉起。
    pub executable: PathBuf,
    /// 便携锚点形态（ADR-0020），仅用于账号级内核锁定的持久化与诊断。
    pub stored_path: String,
}

impl BrowserInstallation {
    pub fn new(
        engine: BrowserEngine,
        executable: impl Into<PathBuf>,
        stored_path: impl Into<String>,
    ) -> Self {
        Self {
            engine,
            executable: executable.into(),
            stored_path: stored_path.into(),
        }
    }
}

/// 账号创建时锁定的浏览器内核。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedBrowserEngine {
    pub engine: BrowserEngine,
    /// 锁定当时的便携存储路径，仅用于锁定内核缺失时的诊断提示。
    pub stored_path: String,
}

impl LockedBrowserEngine {
    pub fn new(engine: BrowserEngine, stored_path: impl Into<String>) -> Self {
        Self {
            engine,
            stored_path: stored_path.into(),
        }
    }
}

/// 本次内核选择的来源，用于诊断与审计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserSelectionSource {
    /// 沿用账号创建时锁定的内核，系统默认浏览器切换不会影响它。
    Locked,
    /// 新会话按系统默认浏览器解析。
    SystemDefault,
    /// 系统默认浏览器不是 Chrome / Edge，按固定回退顺序取已安装者。
    InstalledFallback,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedBrowser {
    pub installation: BrowserInstallation,
    pub source: BrowserSelectionSource,
}

impl ResolvedBrowser {
    pub fn engine(&self) -> BrowserEngine {
        self.installation.engine
    }
}

/// 纯函数内核解析：账号锁定 → 系统默认（限 Chrome/Edge）→ 固定回退顺序。
pub fn resolve_browser(
    locked: Option<&LockedBrowserEngine>,
    default_engine: Option<BrowserEngine>,
    installed: &[BrowserInstallation],
) -> Result<ResolvedBrowser, BrowserHostError> {
    if let Some(locked) = locked {
        let installation = installed
            .iter()
            .find(|installation| installation.engine == locked.engine)
            .cloned()
            .ok_or_else(|| BrowserHostError::LockedEngineUnavailable {
                engine: locked.engine,
                stored_path: locked.stored_path.clone(),
            })?;
        return Ok(ResolvedBrowser {
            installation,
            source: BrowserSelectionSource::Locked,
        });
    }

    if let Some(default_engine) = default_engine {
        if let Some(installation) = installed
            .iter()
            .find(|installation| installation.engine == default_engine)
            .cloned()
        {
            return Ok(ResolvedBrowser {
                installation,
                source: BrowserSelectionSource::SystemDefault,
            });
        }
    }

    BrowserEngine::FALLBACK_ORDER
        .iter()
        .find_map(|engine| {
            installed
                .iter()
                .find(|installation| installation.engine == *engine)
                .cloned()
        })
        .map(|installation| ResolvedBrowser {
            installation,
            source: BrowserSelectionSource::InstalledFallback,
        })
        .ok_or(BrowserHostError::NoSupportedBrowser)
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
