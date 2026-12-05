use super::super::test_support::{
    cookie_credentials, create_web_account, fixture_root, locked_fake_host_with_exec,
    open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::*;
use crate::backend::domain::WebBrowserEngine;
use crate::backend::infrastructure::browser_host::test_support::TestDir;
use crate::backend::infrastructure::browser_host::{BrowserEngine, BrowserLaunchMode};
use crate::backend::infrastructure::tasks::TaskState;
use std::fs;

#[tokio::test(flavor = "multi_thread")]
async fn keepalive_is_disabled_by_default_and_never_pops_window_in_shadow_mode() {
    let root = fixture_root("keepalive");
    let dir = TestDir::new("keepalive");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service = open_service_with_fake_browser(&root, host.clone(), None).await;

    assert!(
        !service
            .backend_settings()
            .unwrap()
            .web_account_keep_alive_enabled(),
        "24h keepalive must default to disabled"
    );

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  const token = input.credentials?.cookies?.[0]?.value;
  if (token === "expired") {
    sdk.emitNeedInteractive({
      reason: "login_required",
      target_url: "https://gemini.google.com/",
      message: "Google session expired"
    });
    return { status: "error", error_code: "session_expired", error_message: "expired" };
  }
  sdk.emitCredentialsUpdated({
    cookies: [{ name: "SID", value: "refreshed-sid", domain: "gemini.google.com", http_only: true, secure: true }],
    user_agent: "Mozilla/5.0 Keepalive"
  });
  return { status: "ok" };
});
"#;
    seed_v2_site_adapter(
        &service,
        &root,
        "gemini-web",
        &["http", "headless", "interactive"],
        plugin_js,
    )
    .await;

    let exe = Some(exe_path.to_string_lossy().to_string());
    let valid = create_web_account(
        &service,
        "gemini-web",
        "Valid Gemini",
        Some(WebBrowserEngine::Chrome),
        exe.clone(),
        Some(cookie_credentials("SID", "valid-1", "gemini.google.com")),
        false,
    )
    .await;
    let expired = create_web_account(
        &service,
        "gemini-web",
        "Expired Gemini",
        Some(WebBrowserEngine::Chrome),
        exe,
        Some(cookie_credentials("SID", "expired", "gemini.google.com")),
        false,
    )
    .await;

    // With keep_alive_enabled = false, pass is a no-op.
    let noop_report = service.run_web_keepalive_pass_once().await.unwrap();
    assert_eq!(noop_report.checked_accounts, 0);

    // Invalid interval_hours rejected.
    let invalid = service
        .set_web_account_keepalive(WebAccountKeepaliveParams {
            account_id: valid.account.id.clone(),
            enabled: true,
            interval_hours: Some(0),
        })
        .await;
    assert!(invalid.is_err());

    // Enable keepalive on both accounts.
    service
        .set_web_account_keepalive(WebAccountKeepaliveParams {
            account_id: valid.account.id.clone(),
            enabled: true,
            interval_hours: Some(24),
        })
        .await
        .unwrap();
    service
        .set_web_account_keepalive(WebAccountKeepaliveParams {
            account_id: expired.account.id.clone(),
            enabled: true,
            interval_hours: Some(24),
        })
        .await
        .unwrap();

    let mut rx = service.runtime.task_runtime().subscribe();
    let report = service
        .run_web_keepalive_pass_once()
        .await
        .expect("keepalive pass runs");
    assert_eq!(report.checked_accounts, 2);
    assert_eq!(report.refreshed_accounts, 1);
    assert_eq!(report.needs_reauth_accounts, 1);
    assert_eq!(report.failed_accounts, 0);

    // Never launches interactive window.
    assert!(
        !host
            .launches()
            .iter()
            .any(|l| matches!(l.mode, BrowserLaunchMode::Interactive { .. })),
        "Shadow keepalive must NEVER pop an interactive window"
    );

    assert_eq!(
        TaskKind::WebAccountKeepalive.default_admission(),
        TaskAdmission::Shadow
    );
    let mut saw_shadow_task = false;
    while let Ok(snap) = rx.try_recv() {
        if snap.kind == TaskKind::WebAccountKeepalive && snap.state == TaskState::Succeeded {
            assert!(!snap.user_visible);
            saw_shadow_task = true;
        }
    }
    assert!(
        saw_shadow_task,
        "keepalive must run under TaskAdmission::Shadow"
    );

    let refreshed_creds = service
        .account_credential_store()
        .read(&valid.account.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        refreshed_creds.cookie_jar.unwrap().cookies[0].value,
        "refreshed-sid"
    );

    let expired_reloaded = service.get_account(&expired.account.id).await.unwrap();
    assert_eq!(expired_reloaded.account.status, AccountStatus::NeedsReauth);
    assert_eq!(
        expired_reloaded.account.last_error_code.as_deref(),
        Some("session_expired")
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
