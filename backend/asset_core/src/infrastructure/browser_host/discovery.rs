use std::path::PathBuf;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::backend::infrastructure::browser_host::{
    BrowserEngine, BrowserHostError, BrowserInstallation, LockedBrowserEngine,
};
use crate::backend::infrastructure::host_process::{
    is_executable_file, run_host_command, HostCommandSpec, HostInput,
};
use crate::backend::infrastructure::path_utils::normalize_std_path_for_storage;

const DEFAULT_BROWSER_PROBE_TIMEOUT: Duration = Duration::from_secs(5);
const PROBE_STDOUT_LIMIT: usize = 128 * 1024;
const PROBE_STDERR_LIMIT: usize = 16 * 1024;

/// 按固定回退顺序探测本机已安装的 Chrome / Edge。
pub fn discover_host_installations() -> Vec<BrowserInstallation> {
    BrowserEngine::FALLBACK_ORDER
        .iter()
        .filter_map(|engine| locate_installation(*engine))
        .collect()
}

pub fn locate_installation(engine: BrowserEngine) -> Option<BrowserInstallation> {
    let executable = candidate_executables(engine)
        .into_iter()
        .find(|candidate| is_executable_file(candidate))
        .or_else(|| {
            candidate_program_names(engine)
                .into_iter()
                .find_map(|name| which::which(name).ok())
        })?;
    let stored_path = normalize_std_path_for_storage(&executable).ok()?;
    Some(BrowserInstallation::new(engine, executable, stored_path))
}

/// 解析账号锁定的内核：逐字复用创建时记录的便携二进制路径。
///
/// 锁定语义是「永久使用同一份二进制」（Chromium 安全存储密钥与 Profile 绑定），
/// 因此这里**不会**回退到同内核的其它安装位置：目标二进制已卸载时返回结构化错误，
/// 由上层引导用户重新绑定内核。
pub fn resolve_locked_browser(
    locked: &LockedBrowserEngine,
) -> Result<BrowserInstallation, BrowserHostError> {
    let unavailable = || BrowserHostError::LockedEngineUnavailable {
        engine: locked.engine,
        stored_path: locked.stored_path.clone(),
    };
    let executable = crate::backend::infrastructure::path_utils::expand_path(&locked.stored_path)
        .map_err(|_| unavailable())?;
    if !is_executable_file(&executable) {
        return Err(unavailable());
    }
    Ok(BrowserInstallation::new(
        locked.engine,
        executable,
        locked.stored_path.clone(),
    ))
}

/// 探测系统默认浏览器；仅当其为 Chrome / Edge 时返回。
pub async fn probe_default_engine() -> Option<BrowserEngine> {
    let (program, args) = default_browser_probe_command()?;
    let spec = HostCommandSpec {
        program,
        args,
        env: Vec::new(),
        working_dir: None,
        stdin: HostInput::Null,
        timeout: DEFAULT_BROWSER_PROBE_TIMEOUT,
        stdout_limit: PROBE_STDOUT_LIMIT,
        stderr_limit: PROBE_STDERR_LIMIT,
    };
    let output = run_host_command(spec, CancellationToken::new())
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_default_browser_probe_output(&String::from_utf8_lossy(&output.stdout))
}

fn parse_default_browser_probe_output(stdout: &str) -> Option<BrowserEngine> {
    #[cfg(target_os = "macos")]
    {
        parse_macos_default_handler(stdout)
            .and_then(|bundle| detect_engine_from_identifier(&bundle))
    }
    #[cfg(windows)]
    {
        parse_windows_default_prog_id(stdout)
            .and_then(|prog_id| detect_engine_from_identifier(&prog_id))
    }
    #[cfg(all(not(target_os = "macos"), not(windows)))]
    {
        detect_engine_from_identifier(stdout)
    }
}

/// 把系统默认浏览器标识（bundle id / ProgId / desktop entry）映射为受管内核。
///
/// 非 Chrome / Edge（如 Safari、Firefox、Chromium）返回 `None`，交由固定回退顺序兜底。
pub fn detect_engine_from_identifier(raw: &str) -> Option<BrowserEngine> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized.contains("chromium") {
        return None;
    }
    if let Some(engine) = BrowserEngine::parse(&normalized) {
        return Some(engine);
    }
    let without_desktop_suffix = normalized.trim_end_matches(".desktop");
    if let Some(engine) = BrowserEngine::parse(without_desktop_suffix) {
        return Some(engine);
    }
    if without_desktop_suffix.contains("edg") {
        return Some(BrowserEngine::Edge);
    }
    if without_desktop_suffix.contains("chrome") {
        return Some(BrowserEngine::Chrome);
    }
    None
}

/// 解析 macOS LaunchServices 安全 plist（`plutil -convert json` 输出）中的 https 处理器。
pub fn parse_macos_default_handler(plist_json: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(plist_json).ok()?;
    let handlers = value.get("LSHandlers")?.as_array()?;
    for scheme in ["https", "http"] {
        let handler = handlers.iter().find_map(|handler| {
            let handler_scheme = handler.get("LSHandlerURLScheme")?.as_str()?;
            if !handler_scheme.eq_ignore_ascii_case(scheme) {
                return None;
            }
            handler
                .get("LSHandlerRoleAll")
                .or_else(|| handler.get("LSHandlerRoleViewer"))?
                .as_str()
                .map(str::to_string)
        });
        if handler.is_some() {
            return handler;
        }
    }
    None
}

/// 解析 Windows `reg query ...\UrlAssociations\https\UserChoice /v ProgId` 输出。
#[cfg_attr(not(windows), allow(dead_code))]
pub fn parse_windows_default_prog_id(output: &str) -> Option<String> {
    output.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let name = parts.next()?;
        if !name.eq_ignore_ascii_case("ProgId") {
            return None;
        }
        let kind = parts.next()?;
        if !kind.eq_ignore_ascii_case("REG_SZ") {
            return None;
        }
        parts.next().map(str::to_string)
    })
}

#[cfg(target_os = "macos")]
fn default_browser_probe_command() -> Option<(PathBuf, Vec<String>)> {
    let home = dirs::home_dir()?;
    let plist = home
        .join("Library")
        .join("Preferences")
        .join("com.apple.LaunchServices")
        .join("com.apple.launchservices.secure.plist");
    if !plist.is_file() {
        return None;
    }
    Some((
        PathBuf::from("/usr/bin/plutil"),
        vec![
            "-convert".to_string(),
            "json".to_string(),
            "-o".to_string(),
            "-".to_string(),
            plist.to_string_lossy().into_owned(),
        ],
    ))
}

#[cfg(windows)]
fn default_browser_probe_command() -> Option<(PathBuf, Vec<String>)> {
    Some((
        PathBuf::from("reg"),
        vec![
            "query".to_string(),
            r"HKCU\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice"
                .to_string(),
            "/v".to_string(),
            "ProgId".to_string(),
        ],
    ))
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
fn default_browser_probe_command() -> Option<(PathBuf, Vec<String>)> {
    Some((
        PathBuf::from("xdg-settings"),
        vec!["get".to_string(), "default-web-browser".to_string()],
    ))
}

#[cfg(target_os = "macos")]
pub fn candidate_executables(engine: BrowserEngine) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let bundles: &[&str] = match engine {
        BrowserEngine::Chrome => &["Google Chrome.app/Contents/MacOS/Google Chrome"],
        BrowserEngine::Edge => &["Microsoft Edge.app/Contents/MacOS/Microsoft Edge"],
    };
    if let Some(home) = dirs::home_dir() {
        candidates.extend(
            bundles
                .iter()
                .map(|bundle| home.join("Applications").join(bundle)),
        );
    }
    candidates.extend(
        bundles
            .iter()
            .map(|bundle| PathBuf::from("/Applications").join(bundle)),
    );
    candidates
}

#[cfg(windows)]
pub fn candidate_executables(engine: BrowserEngine) -> Vec<PathBuf> {
    let relative: &[&str] = match engine {
        BrowserEngine::Chrome => &["Google\\Chrome\\Application\\chrome.exe"],
        BrowserEngine::Edge => &["Microsoft\\Edge\\Application\\msedge.exe"],
    };
    let mut roots: Vec<PathBuf> = Vec::new();
    for variable in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        if let Some(root) = std::env::var_os(variable) {
            roots.push(PathBuf::from(root));
        }
    }
    roots
        .into_iter()
        .flat_map(|root| relative.iter().map(move |path| root.join(path)))
        .collect()
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
pub fn candidate_executables(engine: BrowserEngine) -> Vec<PathBuf> {
    let paths: &[&str] = match engine {
        BrowserEngine::Chrome => &[
            "/usr/bin/google-chrome",
            "/usr/bin/google-chrome-stable",
            "/opt/google/chrome/google-chrome",
        ],
        BrowserEngine::Edge => &[
            "/usr/bin/microsoft-edge",
            "/usr/bin/microsoft-edge-stable",
            "/opt/microsoft/msedge/msedge",
        ],
    };
    paths.iter().map(PathBuf::from).collect()
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
fn candidate_program_names(engine: BrowserEngine) -> Vec<&'static str> {
    match engine {
        BrowserEngine::Chrome => vec!["google-chrome", "google-chrome-stable"],
        BrowserEngine::Edge => vec!["microsoft-edge", "microsoft-edge-stable"],
    }
}

#[cfg(any(target_os = "macos", windows))]
fn candidate_program_names(_engine: BrowserEngine) -> Vec<&'static str> {
    Vec::new()
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
