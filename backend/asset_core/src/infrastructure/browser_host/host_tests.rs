use super::*;
use crate::backend::infrastructure::browser_host::test_support::{FakeBrowserHost, TestDir};
use crate::backend::infrastructure::browser_host::{
    BrowserSessionRuntime, DEFAULT_INTERACTIVE_TIMEOUT,
};
use std::sync::Arc;

#[test]
fn browser_host_seam_accepts_injectable_test_double() {
    let dir = TestDir::new("host-seam");
    let host: Arc<dyn BrowserHost> = FakeBrowserHost::new(Vec::new());
    let runtime = BrowserSessionRuntime::new(host, dir.path());

    assert_eq!(runtime.profiles_root(), dir.path());
    assert_eq!(runtime.interactive_timeout(), DEFAULT_INTERACTIVE_TIMEOUT);
}

#[test]
fn process_exit_describes_code_and_signal_termination() {
    assert_eq!(
        BrowserProcessExit {
            code: Some(0),
            success: true
        }
        .describe(),
        "exit code 0"
    );
    assert_eq!(
        BrowserProcessExit {
            code: None,
            success: false
        }
        .describe(),
        "terminated by signal"
    );
}

#[test]
fn system_host_construction_is_side_effect_free() {
    let host: Arc<dyn BrowserHost> = Arc::new(SystemBrowserHost::new());
    // 仅验证生产接缝可实例化并满足 `Send + Sync` 对象安全约束，不启动真实浏览器。
    assert!(Arc::strong_count(&host) == 1);
}
