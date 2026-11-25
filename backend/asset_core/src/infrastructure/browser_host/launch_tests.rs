use super::*;
use std::path::PathBuf;

fn request(mode: BrowserLaunchMode) -> BrowserLaunchRequest {
    BrowserLaunchRequest {
        engine: BrowserEngine::Chrome,
        executable: PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        profile_dir: PathBuf::from("/tmp/web-profiles/account-a"),
        cdp_port: 51_234,
        mode,
        disk_cache_limit_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn headless_arguments_are_isolated_and_site_agnostic() {
    let arguments = request(BrowserLaunchMode::Headless).arguments();

    assert!(arguments.contains(&"--headless=new".to_string()));
    assert!(arguments.contains(&"--user-data-dir=/tmp/web-profiles/account-a".to_string()));
    assert!(arguments.contains(&"--remote-debugging-port=51234".to_string()));
    assert!(arguments.contains(&"--remote-debugging-address=127.0.0.1".to_string()));
    assert!(arguments.contains(&"--disk-cache-size=67108864".to_string()));
    assert!(arguments.contains(&"--no-first-run".to_string()));
    assert!(arguments.contains(&"--no-default-browser-check".to_string()));
    assert!(
        !arguments
            .iter()
            .any(|argument| argument.starts_with("--app=")),
        "无头实例不得携带 --app"
    );
    assert!(
        !arguments.iter().any(|argument| argument.contains("http")),
        "控制面不得注入任何站点 URL"
    );
}

#[test]
fn interactive_arguments_pass_target_url_verbatim() {
    let target = "https://example.invalid/some/path?x=1";
    let arguments = request(BrowserLaunchMode::Interactive {
        target_url: target.to_string(),
    })
    .arguments();

    assert!(arguments.contains(&format!("--app={target}")));
    assert!(!arguments.contains(&"--headless=new".to_string()));
    assert_eq!(
        arguments
            .iter()
            .filter(|argument| argument.starts_with("--app="))
            .count(),
        1,
        "有头窗口只允许一个 --app 入口"
    );
}

#[test]
fn endpoint_uses_allocated_port() {
    let request = request(BrowserLaunchMode::Headless);
    assert_eq!(request.cdp_endpoint(), "http://127.0.0.1:51234");
}

#[test]
fn default_interactive_timeout_is_three_minutes() {
    assert_eq!(DEFAULT_INTERACTIVE_TIMEOUT.as_secs(), 180);
}

#[test]
fn launch_mode_reports_headless_kind() {
    assert!(BrowserLaunchMode::Headless.is_headless());
    assert!(!BrowserLaunchMode::Interactive {
        target_url: "https://example.invalid".to_string()
    }
    .is_headless());
}
