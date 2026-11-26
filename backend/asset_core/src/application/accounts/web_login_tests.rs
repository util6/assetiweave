use super::super::test_support::{
    fixture_root, locked_fake_host_with_exec, open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::*;
use crate::backend::domain::WebBrowserEngine;
use crate::backend::infrastructure::browser_host::test_support::TestDir;
use crate::backend::infrastructure::browser_host::{BrowserEngine, BrowserLaunchMode};
use crate::backend::infrastructure::path_utils::expand_path;
use crate::backend::infrastructure::tasks::{TaskKind, TaskState};
use std::fs;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn managed_login_pipeline_creates_locked_account_with_0600_creds_and_dedups_relogin() {
    let root = fixture_root("login-ok");
    let dir = TestDir::new("login-ok");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  if (input.action !== "login") {
    return { status: "error", error_code: "unexpected_action" };
  }
  sdk.emitProgress({ stage: "auth_verify", message: "waiting login", current: 1, total: 1 });
  sdk.emitIdentity({
    account_identifier: "bob@example.com",
    display_name: "Bob",
    avatar_url: "https://example.com/bob.png",
    expires_at: "2027-06-01T00:00:00Z"
  });
  sdk.emitCredentialsUpdated({
    cookies: [{ name: "sid", value: "bob-secret-cookie", domain: "chatgpt.com", http_only: true, secure: true }],
    user_agent: "Mozilla/5.0 Login"
  });
  return { status: "ok" };
});
"#;
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["interactive"], plugin_js).await;

    let handle = service
        .start_web_account_login(WebAccountLoginParams {
            site_id: "chatgpt-web".to_string(),
            account_id: None,
            target_url: None,
            display_name: None,
            keep_alive_enabled: true,
        })
        .expect("start login task");
    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("login finished");
    assert_eq!(snapshot.kind, TaskKind::WebAccountLogin);
    assert_eq!(snapshot.state, TaskState::Succeeded);

    let login_result: WebAccountLoginResult =
        serde_json::from_value(snapshot.result.expect("login result")).expect("decode result");
    assert!(login_result.created);
    assert_eq!(
        login_result.account.account.account_identifier.as_deref(),
        Some("bob@example.com")
    );
    assert_eq!(login_result.account.account.display_name, "Bob");
    let web_sync = login_result.account.web_sync.expect("web_sync");
    assert_eq!(web_sync.browser_engine, Some(WebBrowserEngine::Chrome));
    assert!(web_sync.keep_alive_enabled);
    assert_eq!(
        expand_path(web_sync.browser_binary_stored_path.as_deref().unwrap()).unwrap(),
        exe_path
    );
    assert_eq!(
        host.last_launch().mode,
        BrowserLaunchMode::Interactive {
            target_url: "https://chatgpt-web.example.com/".to_string()
        }
    );
    assert_eq!(host.last_process().terminate_calls(), 1);

    let creds = service
        .account_credential_store()
        .read(&login_result.account.account.id)
        .unwrap()
        .expect("0600 credentials stored");
    assert_eq!(
        creds.cookie_jar.unwrap().cookies[0].value,
        "bob-secret-cookie"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = service
            .account_credential_store()
            .path_for(&login_result.account.account.id)
            .unwrap();
        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    // Repeating login for same account_identifier deduplicates instead of creating a second row.
    let second = service
        .execute_web_account_login(
            WebAccountLoginParams {
                site_id: "chatgpt-web".to_string(),
                account_id: None,
                target_url: None,
                display_name: None,
                keep_alive_enabled: false,
            },
            None,
        )
        .await
        .expect("relogin dedup");
    assert!(!second.created);
    assert_eq!(second.account.account.id, login_result.account.account.id);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn managed_login_user_close_cancels_cleanly_without_dirty_account() {
    let root = fixture_root("login-cancel");
    let dir = TestDir::new("login-cancel");
    let (host, _) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async () => {
  await sdk.sleep(5000);
  return { status: "ok" };
});
"#;
    seed_v2_site_adapter(&service, &root, "gemini-web", &["interactive"], plugin_js).await;

    let host_clone = host.clone();
    tokio::spawn(async move {
        for _ in 0..50 {
            if host_clone.launch_count() >= 1 {
                host_clone.last_process().simulate_user_closed();
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });

    let err = service
        .execute_web_account_login(
            WebAccountLoginParams {
                site_id: "gemini-web".to_string(),
                account_id: None,
                target_url: None,
                display_name: None,
                keep_alive_enabled: false,
            },
            None,
        )
        .await
        .expect_err("closed login must cancel");
    assert!(matches!(err, AppError::Cancelled(_)));
    assert!(service
        .list_accounts(Default::default())
        .await
        .unwrap()
        .is_empty());

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
