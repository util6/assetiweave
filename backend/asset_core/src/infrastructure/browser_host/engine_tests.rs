use super::*;
use crate::backend::infrastructure::browser_host::test_support::installation;

#[test]
fn parse_accepts_persisted_and_platform_identifiers() {
    assert_eq!(BrowserEngine::parse("chrome"), Some(BrowserEngine::Chrome));
    assert_eq!(
        BrowserEngine::parse("  Google-Chrome "),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(
        BrowserEngine::parse("com.google.chrome"),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(
        BrowserEngine::parse("ChromeHTML"),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(BrowserEngine::parse("msedge"), Some(BrowserEngine::Edge));
    assert_eq!(
        BrowserEngine::parse("com.microsoft.edgemac"),
        Some(BrowserEngine::Edge)
    );
    assert_eq!(BrowserEngine::parse("MSEdgeHTM"), Some(BrowserEngine::Edge));
    assert_eq!(BrowserEngine::parse("safari"), None);
    assert_eq!(BrowserEngine::parse(""), None);
}

#[test]
fn fallback_order_is_chrome_then_edge() {
    assert_eq!(
        BrowserEngine::FALLBACK_ORDER,
        [BrowserEngine::Chrome, BrowserEngine::Edge]
    );
}

#[test]
fn new_session_prefers_supported_system_default() {
    let installed = vec![
        installation(BrowserEngine::Chrome),
        installation(BrowserEngine::Edge),
    ];

    let resolved =
        select_new_session_browser(Some(BrowserEngine::Edge), &installed).expect("系统默认可解析");

    assert_eq!(resolved.engine(), BrowserEngine::Edge);
    assert_eq!(resolved.source, BrowserSelectionSource::SystemDefault);
    assert_eq!(resolved.installation.executable, installed[1].executable);
}

#[test]
fn absent_default_falls_back_to_installed_order() {
    let installed = vec![
        installation(BrowserEngine::Chrome),
        installation(BrowserEngine::Edge),
    ];

    let resolved = select_new_session_browser(None, &installed).expect("应回退到 Chrome");
    assert_eq!(resolved.engine(), BrowserEngine::Chrome);
    assert_eq!(resolved.source, BrowserSelectionSource::InstalledFallback);
}

#[test]
fn default_engine_that_is_not_installed_falls_back_to_installed_order() {
    let installed = vec![installation(BrowserEngine::Edge)];

    let resolved = select_new_session_browser(Some(BrowserEngine::Chrome), &installed)
        .expect("应回退到已安装的 Edge");
    assert_eq!(resolved.engine(), BrowserEngine::Edge);
    assert_eq!(resolved.source, BrowserSelectionSource::InstalledFallback);
}

#[test]
fn no_installed_browser_reports_not_installed() {
    let error = select_new_session_browser(None, &[]).expect_err("没有任何浏览器时必须报错");
    assert_eq!(error.code(), "browser_not_installed");
    assert!(!error.retryable());
}

#[test]
fn engine_serializes_with_lowercase_names() {
    let json = serde_json::to_string(&BrowserEngine::Chrome).expect("序列化应成功");
    assert_eq!(json, "\"chrome\"");
    let parsed: BrowserEngine = serde_json::from_str("\"edge\"").expect("反序列化应成功");
    assert_eq!(parsed, BrowserEngine::Edge);
}
