use super::*;

#[test]
fn structured_error_codes_are_stable() {
    assert_eq!(
        BrowserHostError::NoSupportedBrowser.code(),
        "browser_not_installed"
    );
    assert_eq!(
        BrowserHostError::launch_failed("x").code(),
        "browser_launch_failed"
    );
    assert_eq!(
        BrowserHostError::invalid_request("x").code(),
        "browser_invalid_request"
    );
    assert_eq!(
        BrowserHostError::profile_unavailable("x").code(),
        "browser_profile_unavailable"
    );
    assert_eq!(
        BrowserHostError::port_unavailable("x").code(),
        "browser_port_unavailable"
    );
    assert_eq!(
        BrowserHostError::cancelled("x").code(),
        "browser_session_cancelled"
    );
    assert_eq!(BrowserHostError::io("x").code(), "browser_io_error");
    assert_eq!(
        BrowserHostError::LockedEngineUnavailable {
            engine: BrowserEngine::Chrome,
            stored_path: "~/fake/chrome".to_string(),
        }
        .code(),
        "browser_locked_engine_unavailable"
    );
}

#[test]
fn retryability_matches_failure_nature() {
    assert!(!BrowserHostError::NoSupportedBrowser.retryable());
    assert!(!BrowserHostError::invalid_request("x").retryable());
    assert!(!BrowserHostError::LockedEngineUnavailable {
        engine: BrowserEngine::Chrome,
        stored_path: "~/fake/chrome".to_string(),
    }
    .retryable());
    assert!(BrowserHostError::launch_failed("x").retryable());
    assert!(BrowserHostError::cancelled("x").retryable());
}

#[test]
fn errors_convert_into_infra_error_without_becoming_retryable_by_default() {
    use crate::backend::infrastructure::InfraError;

    let missing: InfraError = BrowserHostError::NoSupportedBrowser.into();
    assert!(missing.contains("Chrome"));
    assert!(!missing.retryable(), "浏览器未安装不是可重试失败");

    let invalid: InfraError = BrowserHostError::invalid_request("bad url").into();
    assert!(!invalid.retryable());

    let launch: InfraError = BrowserHostError::launch_failed("boom").into();
    assert!(launch.retryable(), "启动失败允许重试");
}
