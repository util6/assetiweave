use super::*;
use crate::backend::infrastructure::browser_host::test_support::{locked_executable, TestDir};

const MACOS_PLIST_EDGE_DEFAULT: &str = r#"{
  "LSHandlers": [
    { "LSHandlerURLScheme": "mailto", "LSHandlerRoleAll": "com.apple.mail" },
    { "LSHandlerURLScheme": "http", "LSHandlerRoleAll": "com.google.chrome" },
    { "LSHandlerURLScheme": "https", "LSHandlerRoleAll": "com.microsoft.edgemac" }
  ]
}"#;

#[test]
fn macos_secure_plist_yields_https_handler() {
    let bundle =
        parse_macos_default_handler(MACOS_PLIST_EDGE_DEFAULT).expect("应解析出 https 处理器");
    assert_eq!(bundle, "com.microsoft.edgemac");
    assert_eq!(
        detect_engine_from_identifier(&bundle),
        Some(BrowserEngine::Edge)
    );
}

#[test]
fn macos_plist_without_supported_handler_yields_none() {
    let plist = r#"{ "LSHandlers": [ { "LSHandlerURLScheme": "https", "LSHandlerRoleAll": "com.apple.safari" } ] }"#;
    let bundle = parse_macos_default_handler(plist).expect("应解析出处理器");
    assert_eq!(detect_engine_from_identifier(&bundle), None);
}

#[test]
fn malformed_macos_plist_is_ignored() {
    assert_eq!(parse_macos_default_handler("not-json"), None);
    assert_eq!(parse_macos_default_handler(r#"{ "LSHandlers": [] }"#), None);
}

#[test]
fn windows_user_choice_prog_id_is_parsed() {
    let output = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\https\\UserChoice\r\n    ProgId    REG_SZ    ChromeHTML\r\n\r\n";
    let prog_id = parse_windows_default_prog_id(output).expect("应解析出 ProgId");
    assert_eq!(prog_id, "ChromeHTML");
    assert_eq!(
        detect_engine_from_identifier(&prog_id),
        Some(BrowserEngine::Chrome)
    );
}

#[test]
fn linux_desktop_entry_is_mapped_to_engine() {
    assert_eq!(
        detect_engine_from_identifier("google-chrome.desktop"),
        Some(BrowserEngine::Chrome)
    );
    assert_eq!(
        detect_engine_from_identifier("microsoft-edge.desktop"),
        Some(BrowserEngine::Edge)
    );
    assert_eq!(detect_engine_from_identifier("firefox.desktop"), None);
    assert_eq!(detect_engine_from_identifier("chromium.desktop"), None);
}

#[test]
fn unsupported_identifiers_are_rejected() {
    assert_eq!(detect_engine_from_identifier("com.apple.safari"), None);
    assert_eq!(detect_engine_from_identifier(""), None);
    assert_eq!(detect_engine_from_identifier("org.mozilla.firefox"), None);
}

#[test]
fn candidate_paths_cover_both_engines() {
    for engine in BrowserEngine::FALLBACK_ORDER {
        let candidates = candidate_executables(engine);
        assert!(
            !candidates.is_empty(),
            "{engine} 必须至少有一个候选安装路径"
        );
    }

    #[cfg(target_os = "macos")]
    {
        assert!(candidate_executables(BrowserEngine::Chrome)
            .iter()
            .any(|path| path.ends_with("Google Chrome.app/Contents/MacOS/Google Chrome")));
        assert!(candidate_executables(BrowserEngine::Edge)
            .iter()
            .any(|path| path.ends_with("Microsoft Edge.app/Contents/MacOS/Microsoft Edge")));
    }
}

#[test]
fn locked_browser_reuses_recorded_binary_verbatim() {
    let dir = TestDir::new("locked-binary");
    let (locked, expected_path) = locked_executable(&dir, BrowserEngine::Chrome);

    let installation = resolve_locked_browser(&locked).expect("锁定二进制存在时应可解析");

    assert_eq!(installation.engine, BrowserEngine::Chrome);
    assert_eq!(installation.executable, expected_path);
    assert_eq!(installation.stored_path, locked.stored_path);
}

#[test]
fn locked_browser_missing_binary_reports_structured_error() {
    let locked = LockedBrowserEngine::new(BrowserEngine::Edge, "~/assetiweave-missing/edge");

    let error = resolve_locked_browser(&locked).expect_err("锁定二进制缺失必须报错");

    assert_eq!(error.code(), "browser_locked_engine_unavailable");
    assert!(!error.retryable());
}

#[test]
fn locked_browser_never_falls_back_to_other_installs() {
    // 即使宿主机另一个位置仍有同内核，锁定路径缺失也必须报错引导重新绑定。
    let locked = LockedBrowserEngine::new(
        BrowserEngine::Chrome,
        "/Applications/Google Chrome-removed.app/Chrome",
    );
    let error = resolve_locked_browser(&locked).expect_err("不得静默改用其它安装点");
    assert_eq!(error.code(), "browser_locked_engine_unavailable");
}
