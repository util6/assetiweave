use super::super::test_support::{
    cookie_credentials, create_web_account, default_fake_host, fixture_root,
    locked_fake_host_with_exec, open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::*;
use crate::backend::domain::WebBrowserEngine;
use crate::backend::infrastructure::browser_host::test_support::TestDir;
use crate::backend::infrastructure::browser_host::{BrowserEngine, BrowserLaunchMode};
use crate::backend::infrastructure::tasks::{TaskKind, TaskState};
use std::fs;

#[tokio::test(flavor = "multi_thread")]
async fn verify_account_runs_http_then_headless_whoami_and_updates_identity_and_credentials() {
    let root = fixture_root("verify-whoami");
    let dir = TestDir::new("verify-whoami");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service = open_service_with_fake_browser(&root, host.clone(), None).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  if (input.action !== "whoami") {
    return { status: "error", error_code: "unexpected_action" };
  }
  if (input.mode === "http") {
    return { status: "error", error_code: "http_tls_blocked", error_message: "need headless" };
  }
  sdk.emitIdentity({
    account_identifier: "alice@openai.com",
    display_name: "Alice Pro",
    avatar_url: "https://example.com/alice.png",
    expires_at: "2027-01-01T00:00:00Z"
  });
  sdk.emitCredentialsUpdated({
    cookies: [{ name: "session", value: "rotated-token", domain: "chatgpt.com", http_only: true, secure: true }],
    user_agent: "Mozilla/5.0 Headless"
  });
  return { status: "ok" };
});
"#;
    seed_v2_site_adapter(
        &service,
        &root,
        "chatgpt-web",
        &["http", "headless", "interactive"],
        plugin_js,
    )
    .await;

    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Pending Name",
        Some(WebBrowserEngine::Chrome),
        Some(exe_path.to_string_lossy().to_string()),
        Some(cookie_credentials("session", "old-token", "chatgpt.com")),
        false,
    )
    .await;

    let verified = service
        .verify_account(AccountVerifyParams {
            account_id: account.account.id.clone(),
        })
        .await
        .expect("verify_account succeeds");

    assert!(verified.verified);
    assert_eq!(verified.status, AccountStatus::Active);
    assert_eq!(host.launch_count(), 1);
    assert_eq!(host.last_launch().mode, BrowserLaunchMode::Headless);
    assert_eq!(host.last_launch().executable, exe_path);

    let reloaded = service.get_account(&account.account.id).await.unwrap();
    assert_eq!(
        reloaded.account.account_identifier.as_deref(),
        Some("alice@openai.com")
    );
    assert_eq!(reloaded.account.display_name, "Alice Pro");
    assert_eq!(
        reloaded.account.expires_at.as_deref(),
        Some("2027-01-01T00:00:00Z")
    );
    let stored = service
        .account_credential_store()
        .read(&account.account.id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.cookie_jar.unwrap().cookies[0].value, "rotated-token");

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_preserves_same_site_and_redacts_secrets_in_last_error_message() {
    let root = fixture_root("verify-samesite-redact");
    let host = default_fake_host();
    let service = open_service_with_fake_browser(&root, host.clone(), None).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async () => {
  sdk.emitCredentialsUpdated({
    cookies: [{
      name: "session",
      value: "raw-verify-secret-123",
      domain: "chatgpt.com",
      http_only: true,
      secure: true,
      sameSite: "Strict"
    }]
  });
  return {
    status: "error",
    error_code: "auth_rejected",
    error_message: "401 Cookie: session=raw-verify-secret-123 Authorization: Bearer verify-jwt-999"
  };
});
"#;
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], plugin_js).await;

    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Verify Redact",
        None,
        None,
        Some(cookie_credentials(
            "session",
            "raw-verify-secret-123",
            "chatgpt.com",
        )),
        false,
    )
    .await;

    let verified = service
        .verify_account(AccountVerifyParams {
            account_id: account.account.id.clone(),
        })
        .await
        .expect("verify completes");
    assert!(!verified.verified);
    let verify_msg = verified.message.as_deref().unwrap();
    assert!(!verify_msg.contains("raw-verify-secret-123"));
    assert!(!verify_msg.contains("verify-jwt-999"));
    assert!(verify_msg.contains("[REDACTED]"));

    let reloaded = service.get_account(&account.account.id).await.unwrap();
    let stored_msg = reloaded.account.last_error_message.as_deref().unwrap();
    assert!(!stored_msg.contains("raw-verify-secret-123"));
    assert!(!stored_msg.contains("verify-jwt-999"));
    assert!(stored_msg.contains("[REDACTED]"));

    let stored_creds = service
        .account_credential_store()
        .read(&account.account.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_creds.cookie_jar.unwrap().cookies[0]
            .same_site
            .as_deref(),
        Some("Strict")
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn verify_account_task_emits_unified_task_updated_events_and_marks_needs_reauth_without_popup(
) {
    let root = fixture_root("verify-task");
    let host = default_fake_host();
    let service = open_service_with_fake_browser(&root, host.clone(), None).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async () => {
  sdk.emitNeedInteractive({
    reason: "challenge",
    target_url: "https://chatgpt.com/challenge",
    message: "Cloudflare challenge"
  });
  return { status: "error", error_code: "challenge_required", error_message: "Cloudflare challenge" };
});
"#;
    seed_v2_site_adapter(
        &service,
        &root,
        "chatgpt-web",
        &["http", "interactive"],
        plugin_js,
    )
    .await;

    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Challenged",
        None,
        None,
        Some(cookie_credentials("session", "v1", "chatgpt.com")),
        false,
    )
    .await;

    let mut rx = service.runtime.task_runtime().subscribe();
    let handle = service
        .start_web_account_verify_task(AccountVerifyParams {
            account_id: account.account.id.clone(),
        })
        .expect("spawn verify task");
    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("task snapshot");
    assert_eq!(snapshot.kind, TaskKind::WebAccountVerify);
    assert_eq!(snapshot.state, TaskState::Succeeded);
    assert_eq!(
        host.launch_count(),
        0,
        "verify must never pop interactive window"
    );

    let mut saw_event = false;
    while let Ok(evt) = rx.try_recv() {
        if evt.task_id == snapshot.task_id {
            saw_event = true;
        }
    }
    assert!(
        saw_event,
        "unified task-updated broadcast should be emitted"
    );

    let reloaded = service.get_account(&account.account.id).await.unwrap();
    assert_eq!(reloaded.account.status, AccountStatus::NeedsReauth);
    assert_eq!(
        reloaded.account.last_error_code.as_deref(),
        Some("challenge_required")
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
