use super::*;
use crate::backend::infrastructure::browser_host::test_support::{
    installation, locked_executable, FakeBrowserHost, TestDir,
};
use crate::backend::infrastructure::browser_host::{
    BrowserEngine, BrowserHostError, BrowserSelectionSource, InteractiveCloseOutcome,
    LockedBrowserEngine,
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const INTERACTIVE_URL: &str = "https://example.invalid/login";

fn port_of(endpoint: &str) -> u16 {
    endpoint
        .rsplit(':')
        .next()
        .expect("端点应含端口")
        .parse()
        .expect("端口应为数字")
}

fn both_engines_host() -> Arc<FakeBrowserHost> {
    FakeBrowserHost::new(vec![
        installation(BrowserEngine::Chrome),
        installation(BrowserEngine::Edge),
    ])
}

#[tokio::test]
async fn headless_session_uses_locked_engine_profile_and_dynamic_port() {
    let dir = TestDir::new("session-headless");
    let host = both_engines_host().with_default_engine(BrowserEngine::Edge);
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());
    let (locked, locked_binary) = locked_executable(&dir, BrowserEngine::Chrome);

    let session = runtime
        .open_headless("acct-1", Some(&locked))
        .await
        .expect("无头会话应启动");

    assert_eq!(session.engine(), BrowserEngine::Chrome);
    assert_eq!(session.selection(), BrowserSelectionSource::Locked);
    assert_eq!(
        session.executable(),
        locked_binary,
        "锁定账号必须逐字复用创建时的二进制"
    );
    assert_eq!(session.profile_dir(), dir.path().join("acct-1"));
    assert!(
        session.profile_dir().is_dir(),
        "隔离 Profile 目录必须已创建"
    );

    let launch = host.last_launch();
    assert_eq!(launch.executable, locked_binary);
    assert_eq!(launch.profile_dir, session.profile_dir());
    assert_eq!(launch.cdp_port, port_of(session.cdp_endpoint()));
    assert!(launch.cdp_port > 0);
    assert!(launch.arguments().contains(&"--headless=new".to_string()));

    session.close().await.expect("关闭应成功");
}

#[tokio::test]
async fn locked_session_ignores_system_default_and_standard_install_layout() {
    let dir = TestDir::new("session-locked-strict");
    let host = both_engines_host().with_default_engine(BrowserEngine::Edge);
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());
    // 锁定一份不在任何标准安装位置的二进制：必须仍然被逐字使用。
    let (locked, locked_binary) = locked_executable(&dir, BrowserEngine::Chrome);

    let session = runtime
        .open_headless("acct-locked", Some(&locked))
        .await
        .expect("锁定会话应启动");

    assert_eq!(session.executable(), locked_binary);
    assert_eq!(host.last_launch().executable, locked_binary);
    session.close().await.expect("关闭应成功");
}

#[tokio::test]
async fn different_accounts_run_concurrently_with_isolated_profiles_and_ports() {
    let dir = TestDir::new("session-concurrent");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    let account_a = runtime
        .open_headless("acct-a", None)
        .await
        .expect("账号 A 应启动");
    let account_b = runtime
        .open_headless("acct-b", None)
        .await
        .expect("账号 B 应并发启动");

    assert_ne!(account_a.profile_dir(), account_b.profile_dir());
    assert_ne!(account_a.cdp_endpoint(), account_b.cdp_endpoint());
    assert_eq!(host.launch_count(), 2);

    account_b.close().await.expect("关闭账号 B 应成功");
    assert!(!account_a.has_exited(), "关闭 B 不得影响 A 的实例");

    account_a.close().await.expect("关闭账号 A 应成功");
}

#[tokio::test]
async fn same_account_serializes_until_previous_session_closes() {
    let dir = TestDir::new("session-serial");
    let host = both_engines_host();
    let runtime = Arc::new(BrowserSessionRuntime::new(host.clone(), dir.path()));

    let first = runtime
        .open_headless("acct-a", None)
        .await
        .expect("首个会话应启动");

    let waiting = {
        let runtime = Arc::clone(&runtime);
        tokio::spawn(async move { runtime.open_headless("acct-a", None).await })
    };

    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    assert_eq!(host.launch_count(), 1, "同账号第二个实例必须等待互斥锁");

    first.close().await.expect("关闭首个会话应成功");

    let second = tokio::time::timeout(std::time::Duration::from_secs(2), waiting)
        .await
        .expect("释放互斥锁后必须放行")
        .expect("等待任务不应 panic")
        .expect("第二个会话应成功启动");
    assert_eq!(host.launch_count(), 2);

    second.close().await.expect("关闭第二个会话应成功");
}

#[tokio::test]
async fn interactive_user_closed_window_reports_user_closed() {
    let dir = TestDir::new("session-user-closed");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    let session = runtime
        .open_interactive("acct-a", INTERACTIVE_URL, None)
        .await
        .expect("接管窗口应启动");
    let process = host.last_process();
    assert!(host
        .last_launch()
        .arguments()
        .contains(&format!("--app={INTERACTIVE_URL}")));

    process.simulate_user_closed();
    let outcome = session.wait_for_close(None).await.expect("接管应结束");

    assert_eq!(outcome, InteractiveCloseOutcome::UserClosed);
    assert!(outcome.is_skipped(), "用户关窗视为跳过该账号");
    assert_eq!(process.terminate_calls(), 0, "用户已关窗，无需再次终止");

    // 账号锁与端口已随会话释放，可立即重开。
    let reopened = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        runtime.open_headless("acct-a", None),
    )
    .await
    .expect("账号锁必须已释放")
    .expect("重开应成功");
    reopened.close().await.expect("关闭应成功");
}

#[tokio::test]
async fn interactive_timeout_terminates_process_and_reports_timeout() {
    let dir = TestDir::new("session-timeout");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path())
        .with_interactive_timeout(std::time::Duration::from_millis(60));

    let session = runtime
        .open_interactive("acct-a", INTERACTIVE_URL, None)
        .await
        .expect("接管窗口应启动");
    let process = host.last_process();

    let started = std::time::Instant::now();
    let outcome = session.wait_for_close(None).await.expect("接管应结束");

    assert_eq!(outcome, InteractiveCloseOutcome::TimedOut);
    assert!(outcome.is_skipped());
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(50),
        "必须等到软超时才收敛"
    );
    assert_eq!(process.terminate_calls(), 1, "超时必须终止并回收进程");
    assert!(process.has_exited());
}

#[tokio::test]
async fn interactive_finish_signal_closes_window_and_reports_completed() {
    let dir = TestDir::new("session-completed");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());
    let finish = CancellationToken::new();

    let session = runtime
        .open_interactive("acct-a", INTERACTIVE_URL, None)
        .await
        .expect("接管窗口应启动");
    let process = host.last_process();

    finish.cancel();
    let outcome = session
        .wait_for_close(Some(&finish))
        .await
        .expect("接管应结束");

    assert_eq!(outcome, InteractiveCloseOutcome::Completed);
    assert!(!outcome.is_skipped());
    assert_eq!(process.terminate_calls(), 1, "插件完成后必须关闭窗口");
    assert!(process.has_exited());
}

#[tokio::test]
async fn headless_session_surfaces_early_process_exit() {
    let dir = TestDir::new("session-early-exit");
    let host = both_engines_host();
    host.exit_on_launch();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    let session = runtime
        .open_headless("acct-a", None)
        .await
        .expect("拉起请求本身应成功");

    let exit = tokio::time::timeout(std::time::Duration::from_secs(1), session.wait_for_exit())
        .await
        .expect("浏览器提前退出必须可观测")
        .expect("退出信号应成功返回");

    assert_eq!(exit.code, Some(1));
    assert!(!exit.success);
    assert!(session.has_exited());

    session.close().await.expect("关闭应成功");
    assert_eq!(
        host.last_process().terminate_calls(),
        0,
        "已退出的进程不应被重复终止"
    );
}

#[tokio::test]
async fn launch_failure_releases_account_lock() {
    let dir = TestDir::new("session-launch-failure");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    host.fail_next_launch(BrowserHostError::launch_failed("注入的启动失败"));
    let error = runtime
        .open_headless("acct-a", None)
        .await
        .err()
        .expect("启动失败必须向上返回");
    assert_eq!(error.code(), "browser_launch_failed");
    assert!(error.retryable());

    let retried = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        runtime.open_headless("acct-a", None),
    )
    .await
    .expect("失败不得残留账号锁")
    .expect("重试应成功");
    retried.close().await.expect("关闭应成功");
}

#[tokio::test]
async fn locked_engine_missing_is_reported_before_any_launch() {
    let dir = TestDir::new("session-locked-missing");
    let host = FakeBrowserHost::new(vec![installation(BrowserEngine::Edge)]);
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());
    let locked = LockedBrowserEngine::new(BrowserEngine::Chrome, "~/fake/chrome");

    let error = runtime
        .open_headless("acct-a", Some(&locked))
        .await
        .err()
        .expect("锁定内核缺失必须报错");

    assert_eq!(error.code(), "browser_locked_engine_unavailable");
    assert_eq!(host.launch_count(), 0, "锁定内核缺失时不得拉起任何浏览器");
}

#[tokio::test]
async fn no_supported_browser_blocks_launch() {
    let dir = TestDir::new("session-no-browser");
    let host = FakeBrowserHost::new(Vec::new());
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    let error = runtime
        .open_headless("acct-a", None)
        .await
        .err()
        .expect("无受管浏览器时必须报错");

    assert_eq!(error.code(), "browser_not_installed");
    assert_eq!(host.launch_count(), 0);
}

#[tokio::test]
async fn new_session_follows_default_and_locked_account_survives_default_switch() {
    let dir = TestDir::new("session-default-switch");
    let host = both_engines_host().with_default_engine(BrowserEngine::Edge);
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    let fresh = runtime
        .open_headless("acct-new", None)
        .await
        .expect("新账号应使用系统默认浏览器");
    assert_eq!(fresh.engine(), BrowserEngine::Edge);
    assert_eq!(fresh.selection(), BrowserSelectionSource::SystemDefault);
    fresh.close().await.expect("关闭应成功");

    // 用户把系统默认切回 Chrome：已锁定 Edge 的老账号不得漂移。
    host.set_default_engine(Some(BrowserEngine::Chrome));
    let (locked, locked_binary) = locked_executable(&dir, BrowserEngine::Edge);
    let existing = runtime
        .open_headless("acct-old", Some(&locked))
        .await
        .expect("老账号应使用锁定内核");

    assert_eq!(existing.engine(), BrowserEngine::Edge);
    assert_eq!(existing.selection(), BrowserSelectionSource::Locked);
    assert_eq!(existing.executable(), locked_binary);
    assert_eq!(host.last_launch().engine, BrowserEngine::Edge);
    existing.close().await.expect("关闭应成功");
}

#[tokio::test]
async fn interactive_requires_target_url() {
    let dir = TestDir::new("session-empty-url");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path());

    let error = runtime
        .open_interactive("acct-a", "   ", None)
        .await
        .err()
        .expect("空目标 URL 必须拒绝");

    assert_eq!(error.code(), "browser_invalid_request");
    assert_eq!(host.launch_count(), 0);
}

#[tokio::test]
async fn runtime_passes_disk_cache_limit_into_launch_arguments() {
    let dir = TestDir::new("session-cache-limit");
    let host = both_engines_host();
    let runtime = BrowserSessionRuntime::new(host.clone(), dir.path()).with_disk_cache_limit(1024);

    let session = runtime
        .open_headless("acct-a", None)
        .await
        .expect("会话应启动");
    assert!(host
        .last_launch()
        .arguments()
        .contains(&"--disk-cache-size=1024".to_string()));

    session.close().await.expect("关闭应成功");
}

#[tokio::test]
async fn dropping_session_holds_account_lock_until_process_is_reaped() {
    let dir = TestDir::new("session-drop-order");
    let host = both_engines_host();
    let runtime = Arc::new(BrowserSessionRuntime::new(host.clone(), dir.path()));
    let session = runtime
        .open_headless("acct-a", None)
        .await
        .expect("会话应启动");

    host.last_process()
        .set_terminate_delay(std::time::Duration::from_millis(120));
    drop(session);

    // 隐式释放也必须等旧进程回收完成，否则同账号会出现新旧实例并存的 Profile 竞争窗口。
    let started = std::time::Instant::now();
    let reopened = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        runtime.open_headless("acct-a", None),
    )
    .await
    .expect("清理完成后必须放行")
    .expect("重开应成功");

    assert!(
        started.elapsed() >= std::time::Duration::from_millis(100),
        "旧实例关停期间不得放行同账号新实例"
    );
    assert_eq!(host.launch_count(), 2);
    reopened.close().await.expect("关闭应成功");
}
