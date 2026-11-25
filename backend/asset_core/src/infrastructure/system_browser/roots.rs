use super::engine::BrowserEngine;
use crate::backend::infrastructure::host_paths::{HostDirectories, HostPlatform};
use std::path::{Path, PathBuf};

/// 某个浏览器内核的「用户数据根目录」。
///
/// `Local State` 与本机全部 Profile 目录都位于该目录下。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserDataRoot {
    pub engine: BrowserEngine,
    pub user_data_dir: PathBuf,
}

impl BrowserDataRoot {
    pub fn local_state_path(&self) -> PathBuf {
        self.user_data_dir.join("Local State")
    }

    pub fn profile_dir(&self, profile_id: &str) -> PathBuf {
        self.user_data_dir.join(profile_id)
    }
}

/// 按平台推导 Chrome / Edge 的用户数据根目录候选。
///
/// 刻意保持纯函数（显式传入平台与基准目录），这样测试可以覆盖三平台布局，
/// 不必依赖开发者本机真实安装了哪些浏览器。
pub fn browser_data_roots_for(
    platform: HostPlatform,
    home: &Path,
    local_app_data: Option<&Path>,
) -> Vec<BrowserDataRoot> {
    let mut roots = Vec::with_capacity(BrowserEngine::ALL.len());
    for engine in BrowserEngine::ALL {
        let Some(dir) = user_data_dir_for(platform, engine, home, local_app_data) else {
            continue;
        };
        roots.push(BrowserDataRoot {
            engine,
            user_data_dir: dir,
        });
    }
    roots
}

fn user_data_dir_for(
    platform: HostPlatform,
    engine: BrowserEngine,
    home: &Path,
    local_app_data: Option<&Path>,
) -> Option<PathBuf> {
    match platform {
        HostPlatform::Macos => {
            let vendor = match engine {
                BrowserEngine::Chrome => "Google/Chrome",
                BrowserEngine::Edge => "Microsoft Edge",
            };
            Some(home.join("Library/Application Support").join(vendor))
        }
        HostPlatform::Windows => {
            let vendor = match engine {
                BrowserEngine::Chrome => "Google/Chrome/User Data",
                BrowserEngine::Edge => "Microsoft/Edge/User Data",
            };
            let base = local_app_data
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join("AppData/Local"));
            Some(base.join(vendor))
        }
        HostPlatform::Linux => {
            let vendor = match engine {
                BrowserEngine::Chrome => "google-chrome",
                BrowserEngine::Edge => "microsoft-edge",
            };
            Some(home.join(".config").join(vendor))
        }
    }
}

/// 当前宿主机上的候选根目录；只做路径推导，不判断是否存在。
pub fn host_browser_data_roots() -> Vec<BrowserDataRoot> {
    let Ok(dirs) = HostDirectories::current() else {
        return Vec::new();
    };
    browser_data_roots_for(
        HostPlatform::current(),
        &dirs.home,
        Some(dirs.local_data.as_path()),
    )
}

#[cfg(test)]
#[path = "roots_tests.rs"]
mod tests;
