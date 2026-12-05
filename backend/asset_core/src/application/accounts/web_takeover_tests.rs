use super::super::test_support::{
    cookie_credentials, create_web_account, default_fake_host, fixture_root,
    locked_fake_host_with_exec, open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::*;
use crate::backend::domain::{CredentialCookie, WebBrowserEngine};
use crate::backend::infrastructure::browser_host::test_support::TestDir;
use crate::backend::infrastructure::browser_host::BrowserLaunchMode;
use crate::backend::infrastructure::conversations::web_plugin_v2::resolve_web_plugin_v2_manifest;
use std::fs;
use std::time::Duration;

#[test]
fn apply_credentials_updated_preserves_auth_type_and_merges_fields() {
    let existing = cookie_credentials("old", "v0", "example.com");
    let event = WebPluginCredentialsUpdatedEvent {
        cookies: vec![CredentialCookie {
            name: "cf_clearance".to_string(),
            value: "fresh-cf".to_string(),
            domain: "example.com".to_string(),
            path: Some("/".to_string()),
            expires_at: None,
            http_only: true,
            secure: true,
            same_site: Some("Lax".to_string()),
        }],
        user_agent: Some("Mozilla/5.0 Fresh".to_string()),
        extra: Some(serde_json::json!({ "accessToken": "jwt-1" })),
    };

    let merged = apply_credentials_updated(Some(&existing), AccountAuthType::CookieJar, &event);
    assert_eq!(merged.auth_type, AccountAuthType::CookieJar);
    assert_eq!(merged.user_agent.as_deref(), Some("Mozilla/5.0 Fresh"));
    assert_eq!(merged.cookie_jar.as_ref().map(|j| j.cookies.len()), Some(1));
    assert_eq!(
        merged.extension,
        Some(serde_json::json!({ "accessToken": "jwt-1" }))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn interactive_session_completes_updates_identity_creds_and_auto_closes_window() {
    let root = fixture_root("takeover-ok");
    let dir = TestDir::new("takeover-ok");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Edge);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  sdk.emitIdentity({
    account_identifier: "takeover@example.com",
    display_name: "Takeover User",
    avatar_url: "https://example.com/a.png"
  });
  sdk.emitCredentialsUpdated({
    cookies: [{ name: "cf_clearance", value: "passed", domain: "example.com", http_only: true, secure: true }],
    user_agent: "Mozilla/5.0 Takeover"
  });
  return { status: "ok", sessions: [] };
});
"#;
    let adapter_dir =
        seed_v2_site_adapter(&service, &root, "chatgpt-web", &["interactive"], plugin_js).await;
    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Initial",
        None,
        None,
        Some(cookie_credentials("sid", "s1", "chatgpt.com")),
        false,
    )
    .await;

    let adapter = crate::backend::application::conversations::conversation_storage::load_adapter(
        service.db.pool(),
        "default",
        "chatgpt-web",
    )
    .await
    .unwrap()
    .unwrap();
    let manifest = resolve_web_plugin_v2_manifest(Some(&adapter), Some(&adapter_dir))
        .unwrap()
        .unwrap();
    let work_dir = root.join("work");

    let outcome = run_interactive_plugin_session(InteractiveSessionParams {
        service: &service,
        manifest: &manifest,
        action: WebPluginAction::Sync,
        auth_type: account.account.auth_type,
        account_id: &account.account.id,
        site_id: "chatgpt-web",
        target_url: "https://chatgpt.com/",
        locked_engine: None,
        credentials: None,
        cursor: None,
        work_dir: &work_dir,
        settings: &serde_json::json!({}),
        persist_realtime: true,
        task_ctx: None,
        stage_id: None,
        cancellation: None,
    })
    .await
    .expect("run interactive");

    match outcome {
        InteractiveSessionOutcome::Completed {
            output,
            engine,
            executable,
        } => {
            assert!(output.is_ok());
            assert_eq!(engine, BrowserEngine::Edge);
            assert_eq!(executable, exe_path);
        }
        other => panic!("expected Completed, got {other:?}"),
    }

    let launch = host.last_launch();
    assert_eq!(
        launch.mode,
        BrowserLaunchMode::Interactive {
            target_url: "https://chatgpt.com/".to_string()
        }
    );
    assert_eq!(host.last_process().terminate_calls(), 1);

    let reloaded = service.get_account(&account.account.id).await.unwrap();
    assert_eq!(
        reloaded.account.account_identifier.as_deref(),
        Some("takeover@example.com")
    );
    assert_eq!(reloaded.account.display_name, "Takeover User");
    assert_eq!(
        reloaded.web_sync.as_ref().and_then(|w| w.browser_engine),
        Some(WebBrowserEngine::Edge)
    );

    let stored = service
        .account_credential_store()
        .read(&account.account.id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.auth_type, AccountAuthType::CookieJar);
    assert_eq!(stored.cookie_jar.unwrap().cookies[0].name, "cf_clearance");

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn interactive_session_distinguishes_user_closed_and_timeout() {
    let root = fixture_root("takeover-cancel");
    let host = default_fake_host();
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_millis(700))).await;

    let slow_plugin = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async () => {
  await sdk.sleep(5000);
  return { status: "ok" };
});
"#;
    let adapter_dir =
        seed_v2_site_adapter(&service, &root, "qwen-web", &["interactive"], slow_plugin).await;
    let account = create_web_account(&service, "qwen-web", "Qwen", None, None, None, false).await;
    let adapter = crate::backend::application::conversations::conversation_storage::load_adapter(
        service.db.pool(),
        "default",
        "qwen-web",
    )
    .await
    .unwrap()
    .unwrap();
    let manifest = resolve_web_plugin_v2_manifest(Some(&adapter), Some(&adapter_dir))
        .unwrap()
        .unwrap();
    let work_dir = root.join("work");

    // 1. UserClosed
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
    let closed_outcome = run_interactive_plugin_session(InteractiveSessionParams {
        service: &service,
        manifest: &manifest,
        action: WebPluginAction::Sync,
        auth_type: AccountAuthType::CookieJar,
        account_id: &account.account.id,
        site_id: "qwen-web",
        target_url: "https://chat.qwen.ai/",
        locked_engine: None,
        credentials: None,
        cursor: None,
        work_dir: &work_dir,
        settings: &serde_json::json!({}),
        persist_realtime: true,
        task_ctx: None,
        stage_id: None,
        cancellation: None,
    })
    .await
    .expect("run user closed");
    assert!(matches!(
        closed_outcome,
        InteractiveSessionOutcome::UserClosed
    ));

    // 2. TimedOut
    let timeout_outcome = run_interactive_plugin_session(InteractiveSessionParams {
        service: &service,
        manifest: &manifest,
        action: WebPluginAction::Sync,
        auth_type: AccountAuthType::CookieJar,
        account_id: &account.account.id,
        site_id: "qwen-web",
        target_url: "https://chat.qwen.ai/",
        locked_engine: None,
        credentials: None,
        cursor: None,
        work_dir: &work_dir,
        settings: &serde_json::json!({}),
        persist_realtime: true,
        task_ctx: None,
        stage_id: None,
        cancellation: None,
    })
    .await
    .expect("run timed out");
    assert!(matches!(
        timeout_outcome,
        InteractiveSessionOutcome::TimedOut
    ));

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
