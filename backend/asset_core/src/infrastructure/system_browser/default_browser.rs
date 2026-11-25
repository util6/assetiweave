use super::engine::BrowserEngine;
use crate::backend::infrastructure::host_paths::HostDirectories;
use std::path::Path;

/// 本机默认浏览器探测接缝。
///
/// 探测只读取系统偏好数据文件/注册表，不触发任何授权弹窗；判定失败一律返回
/// `None`，绝不阻断 Profile 枚举——"是否默认浏览器"只是前端挑选时的辅助提示。
pub trait DefaultBrowserProbe: Send + Sync {
    fn detect(&self) -> Option<BrowserEngine>;
}

/// 宿主机真实探测实现。
pub struct HostDefaultBrowserProbe;

impl DefaultBrowserProbe for HostDefaultBrowserProbe {
    fn detect(&self) -> Option<BrowserEngine> {
        #[cfg(target_os = "macos")]
        {
            let home = HostDirectories::current().ok()?.home;
            detect_macos(
                &home.join("Library/Preferences/com.apple.LaunchServices/com.apple.launchservices.secure.plist"),
            )
        }
        #[cfg(target_os = "windows")]
        {
            detect_windows()
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let home = HostDirectories::current().ok()?.home;
            detect_linux(&home.join(".config/mimeapps.list"))
        }
    }
}

/// 固定返回 `None` 的探测器：用于测试与无需默认浏览器标记的场景。
#[derive(Debug, Default, Clone, Copy)]
pub struct NoDefaultBrowserProbe;

impl DefaultBrowserProbe for NoDefaultBrowserProbe {
    fn detect(&self) -> Option<BrowserEngine> {
        None
    }
}

#[cfg(target_os = "macos")]
fn detect_macos(plist_path: &Path) -> Option<BrowserEngine> {
    let value = plist::Value::from_file(plist_path).ok()?;
    let handlers = value.as_dictionary()?.get("LSHandlers")?.as_array()?;

    for scheme in ["https", "http"] {
        for handler in handlers {
            let Some(entry) = handler.as_dictionary() else {
                continue;
            };
            if entry.get("LSHandlerURLScheme").and_then(|v| v.as_string()) != Some(scheme) {
                continue;
            }
            let bundle = entry
                .get("LSHandlerRoleAll")
                .or_else(|| entry.get("LSHandlerRoleViewer"))
                .and_then(|v| v.as_string());
            if let Some(engine) = bundle.and_then(engine_from_bundle_id) {
                return Some(engine);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn detect_windows() -> Option<BrowserEngine> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let user = RegKey::predef(HKEY_CURRENT_USER);
    for scheme in ["https", "http"] {
        let path = format!(
            r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{scheme}\UserChoice"
        );
        let Ok(key) = user.open_subkey(path) else {
            continue;
        };
        let Ok(prog_id) = key.get_value::<String, _>("ProgId") else {
            continue;
        };
        if let Some(engine) = engine_from_prog_id(&prog_id) {
            return Some(engine);
        }
    }
    None
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn detect_linux(mimeapps_path: &Path) -> Option<BrowserEngine> {
    let text = std::fs::read_to_string(mimeapps_path).ok()?;
    parse_mimeapps_defaults(&text)
}

// 下面四个映射函数是纯函数，故意在所有平台编译，让单测能覆盖三平台偏好格式。
// 每个平台只会用到其中一部分，因此统一豁免"当前平台未使用"的死代码告警。
/// `com.google.chrome` / `com.microsoft.edgemac` 一类的 LaunchServices 标识。
#[allow(dead_code)]
pub(crate) fn engine_from_bundle_id(bundle_id: &str) -> Option<BrowserEngine> {
    let normalized = bundle_id.trim().to_ascii_lowercase();
    if normalized.starts_with("com.google.chrome") {
        Some(BrowserEngine::Chrome)
    } else if normalized.starts_with("com.microsoft.edgemac") {
        Some(BrowserEngine::Edge)
    } else {
        None
    }
}

/// Windows `UserChoice\ProgId` 取值。
#[allow(dead_code)]
pub(crate) fn engine_from_prog_id(prog_id: &str) -> Option<BrowserEngine> {
    let normalized = prog_id.trim().to_ascii_lowercase();
    if normalized.contains("chromehtml") {
        Some(BrowserEngine::Chrome)
    } else if normalized.contains("msedge") || normalized.contains("microsoftedge") {
        Some(BrowserEngine::Edge)
    } else {
        None
    }
}

/// XDG `mimeapps.list` 的 `[Default Applications]` 段。
#[allow(dead_code)]
pub(crate) fn parse_mimeapps_defaults(text: &str) -> Option<BrowserEngine> {
    let mut in_defaults = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_defaults = line.eq_ignore_ascii_case("[Default Applications]");
            continue;
        }
        if !in_defaults {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !matches!(
            key.trim(),
            "x-scheme-handler/https" | "x-scheme-handler/http"
        ) {
            continue;
        }
        // 多个候选以分号分隔，取第一个可识别的。
        for entry in value.split(';') {
            if let Some(engine) = engine_from_desktop_entry(entry) {
                return Some(engine);
            }
        }
    }
    None
}

#[allow(dead_code)]
pub(crate) fn engine_from_desktop_entry(entry: &str) -> Option<BrowserEngine> {
    let normalized = entry.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    if normalized.contains("google-chrome") {
        Some(BrowserEngine::Chrome)
    } else if normalized.contains("microsoft-edge") {
        Some(BrowserEngine::Edge)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "default_browser_tests.rs"]
mod tests;
