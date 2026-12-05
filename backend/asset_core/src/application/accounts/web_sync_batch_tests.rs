use super::super::test_support::{
    cookie_credentials, count_web_records, create_web_account, fixture_root,
    locked_fake_host_with_exec, open_service_with_fake_browser, seed_v2_site_adapter,
};
use super::*;
use crate::backend::domain::WebBrowserEngine;
use crate::backend::infrastructure::browser_host::test_support::TestDir;
use crate::backend::infrastructure::browser_host::{BrowserEngine, BrowserLaunchMode};
use crate::backend::infrastructure::tasks::{TaskKind, TaskState};
use std::fs;
use std::time::Duration;

fn batch_stub_plugin_js() -> &'static str {
    r#"
const fs = require("node:fs");
const path = require("node:path");
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  const traceFile = path.join(path.dirname(input.work_dir), "batch-events.log");
  fs.appendFileSync(traceFile, `${input.account_id}:${input.mode}\n`);
  const role = input.credentials?.cookies?.[0]?.value || "silent_http";
  if (role === "silent_http") {
    return {
      status: "ok",
      sessions: [{
        external_id: `sess-${input.account_id}`,
        title: `Silent HTTP ${input.account_id}`,
        turns: [{ turn_index: 0, user_text: "hi", parts: [{ role: "assistant", kind: "text", text: "ok" }] }]
      }]
    };
  }
  if (role === "silent_headless") {
    if (input.mode === "http") {
      return { status: "error", error_code: "need_browser" };
    }
    return {
      status: "ok",
      sessions: [{
        external_id: `sess-${input.account_id}`,
        title: `Silent Headless ${input.account_id}`,
        turns: [{ turn_index: 0, user_text: "hi", parts: [{ role: "assistant", kind: "text", text: "ok" }] }]
      }]
    };
  }
  if (role === "takeover_slow_close" || role === "takeover_ok") {
    if (input.mode !== "interactive") {
      sdk.emitNeedInteractive({
        reason: role === "takeover_slow_close" ? "challenge" : "login_required",
        target_url: `https://chatgpt.com/${input.account_id}`,
        message: `Need interaction for ${input.account_id}`
      });
      return { status: "error", error_code: "challenge_required" };
    }
    if (role === "takeover_slow_close") {
      await sdk.sleep(5000);
      return { status: "ok", sessions: [] };
    }
    return {
      status: "ok",
      sessions: [{
        external_id: `sess-${input.account_id}`,
        title: `Takeover OK ${input.account_id}`,
        turns: [{ turn_index: 0, user_text: "hi", parts: [{ role: "assistant", kind: "text", text: "ok" }] }]
      }]
    };
  }
  return { status: "error", error_code: "unknown_role" };
});
"#
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_sync_skips_active_account_when_web_plugin_is_not_enabled() {
    let root = fixture_root("batch-plugin-gate");
    let dir = TestDir::new("batch-plugin-gate");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service = open_service_with_fake_browser(&root, host, Some(Duration::from_secs(5))).await;
    seed_v2_site_adapter(
        &service,
        &root,
        "chatgpt-web",
        &["http"],
        batch_stub_plugin_js(),
    )
    .await;
    let view = create_web_account(
        &service,
        "chatgpt-web",
        "Silent HTTP",
        Some(WebBrowserEngine::Chrome),
        Some(exe_path.to_string_lossy().to_string()),
        Some(cookie_credentials("role", "silent_http", "chatgpt.com")),
        false,
    )
    .await;
    let source_id = view
        .web_sync
        .as_ref()
        .expect("web sync config")
        .source_id
        .clone();
    assert_eq!(view.account.status, AccountStatus::Active);

    // External edit: the site's plugin is removed from the declaration even though
    // the account is Active. Sync must skip it and write nothing.
    fs::write(
        root.join("home").join("plugins.json"),
        r#"{"schemaVersion":1,"enabledPlugins":[]}"#,
    )
    .expect("disable web plugin declaration");
    let blocked = service
        .sync_web_accounts_with_context(
            WebAccountsSyncParams {
                account_ids: vec![view.account.id.clone()],
                site_id: None,
                mode: ConversationSyncMode::Incremental,
                allow_interactive: Some(false),
            },
            WebSyncTrigger::BackgroundSilent,
            None,
        )
        .await
        .expect("batch completes");
    assert_eq!(blocked.succeeded_count, 0);
    assert_eq!(count_web_records(&service, &source_id).await, 0);

    // Put the declaration back: sync resumes without a restart.
    fs::write(
        root.join("home").join("plugins.json"),
        r#"{"schemaVersion":1,"enabledPlugins":["chatgpt-web"]}"#,
    )
    .expect("enable web plugin declaration");
    let resumed = service
        .sync_web_accounts_with_context(
            WebAccountsSyncParams {
                account_ids: vec![view.account.id.clone()],
                site_id: None,
                mode: ConversationSyncMode::Incremental,
                allow_interactive: Some(false),
            },
            WebSyncTrigger::BackgroundSilent,
            None,
        )
        .await
        .expect("batch completes");
    assert_eq!(resumed.succeeded_count, 1);
    assert!(count_web_records(&service, &source_id).await > 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_sync_finishes_silent_first_then_serial_takeover_skipping_closed_window() {
    let root = fixture_root("batch-two-phase");
    let dir = TestDir::new("batch-two-phase");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    seed_v2_site_adapter(
        &service,
        &root,
        "chatgpt-web",
        &["http", "headless", "interactive"],
        batch_stub_plugin_js(),
    )
    .await;

    let exe = Some(exe_path.to_string_lossy().to_string());
    let a1 = create_web_account(
        &service,
        "chatgpt-web",
        "Silent HTTP",
        Some(WebBrowserEngine::Chrome),
        exe.clone(),
        Some(cookie_credentials("role", "silent_http", "chatgpt.com")),
        false,
    )
    .await;
    let a2 = create_web_account(
        &service,
        "chatgpt-web",
        "Silent Headless",
        Some(WebBrowserEngine::Chrome),
        exe.clone(),
        Some(cookie_credentials("role", "silent_headless", "chatgpt.com")),
        false,
    )
    .await;
    let a3 = create_web_account(
        &service,
        "chatgpt-web",
        "Takeover UserClose",
        Some(WebBrowserEngine::Chrome),
        exe.clone(),
        Some(cookie_credentials(
            "role",
            "takeover_slow_close",
            "chatgpt.com",
        )),
        false,
    )
    .await;
    let a4 = create_web_account(
        &service,
        "chatgpt-web",
        "Takeover OK",
        Some(WebBrowserEngine::Chrome),
        exe,
        Some(cookie_credentials("role", "takeover_ok", "chatgpt.com")),
        false,
    )
    .await;

    let mut rx = service.runtime.task_runtime().subscribe();
    let a3_id = a3.account.id.clone();
    let host_clone = host.clone();
    tokio::spawn(async move {
        for _ in 0..200 {
            let launches = host_clone.launches();
            if launches.iter().any(|req| {
                matches!(
                    &req.mode,
                    BrowserLaunchMode::Interactive { target_url } if target_url.contains(&a3_id)
                )
            }) {
                host_clone.last_process().simulate_user_closed();
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    });

    let handle = service
        .start_web_accounts_sync_task(WebAccountsSyncParams {
            account_ids: vec![
                a1.account.id.clone(),
                a2.account.id.clone(),
                a3.account.id.clone(),
                a4.account.id.clone(),
            ],
            site_id: None,
            mode: ConversationSyncMode::Incremental,
            allow_interactive: Some(true),
        })
        .expect("start batch sync task");

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("batch finished");
    assert_eq!(snapshot.kind, TaskKind::WebAccountSync);
    assert_eq!(snapshot.state, TaskState::Succeeded);

    let batch_result: WebAccountsSyncResult =
        serde_json::from_value(snapshot.result.expect("batch result")).expect("decode batch");
    assert_eq!(batch_result.succeeded_count, 3);
    assert_eq!(batch_result.skipped_count, 1);
    assert_eq!(batch_result.failed_count, 0);
    assert_eq!(
        batch_result.takeover_queue_order,
        vec![a3.account.id.clone(), a4.account.id.clone()]
    );

    let a3_item = batch_result
        .items
        .iter()
        .find(|i| i.account_id == a3.account.id)
        .unwrap();
    assert_eq!(a3_item.status, WebAccountSyncItemStatus::SkippedUserClosed);
    let a4_item = batch_result
        .items
        .iter()
        .find(|i| i.account_id == a4.account.id)
        .unwrap();
    assert_eq!(a4_item.status, WebAccountSyncItemStatus::Succeeded);
    assert!(a4_item.interactive_used);

    // Silent phase completed before interactive launches began.
    let trace_path = service
        .runtime
        .config()
        .web_sources_root()
        .join("chatgpt-web")
        .join("batch-events.log");
    let lines: Vec<String> = fs::read_to_string(trace_path)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let first_interactive_idx = lines
        .iter()
        .position(|line| line.ends_with(":interactive"))
        .expect("interactive phase ran");
    assert!(
        lines[..first_interactive_idx]
            .iter()
            .any(|l| l == &format!("{}:http", a1.account.id)),
        "a1 silent http must finish before interactive phase; lines={lines:?}"
    );
    assert!(
        lines[..first_interactive_idx]
            .iter()
            .any(|l| l == &format!("{}:headless", a2.account.id)),
        "a2 silent headless must finish before interactive phase; lines={lines:?}"
    );

    // Verify waiting_interactive metadata was published over unified task-updated channel.
    let mut saw_waiting_meta = false;
    while let Ok(evt) = rx.try_recv() {
        if evt.task_id == snapshot.task_id {
            if let Some(meta) = evt.metadata.as_ref() {
                if meta.get("account_id").and_then(|v| v.as_str()) == Some(a3.account.id.as_str()) {
                    saw_waiting_meta = true;
                }
            }
        }
    }
    assert!(
        saw_waiting_meta,
        "waiting_interactive metadata must surface on unified task-updated stream"
    );

    assert_eq!(
        count_web_records(&service, &a1.web_sync.unwrap().source_id).await,
        1
    );
    assert_eq!(
        count_web_records(&service, &a2.web_sync.unwrap().source_id).await,
        1
    );
    assert_eq!(
        count_web_records(&service, &a3.web_sync.unwrap().source_id).await,
        0
    );
    assert_eq!(
        count_web_records(&service, &a4.web_sync.unwrap().source_id).await,
        1
    );
    assert_eq!(
        service
            .get_account(&a3.account.id)
            .await
            .unwrap()
            .account
            .status,
        AccountStatus::NeedsReauth
    );
    assert_eq!(
        service
            .get_account(&a4.account.id)
            .await
            .unwrap()
            .account
            .status,
        AccountStatus::Active
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_sync_timeout_skips_only_timed_out_account_and_silent_mode_never_pops_window() {
    let root = fixture_root("batch-timeout-silent");
    let dir = TestDir::new("batch-timeout-silent");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_millis(900))).await;

    seed_v2_site_adapter(
        &service,
        &root,
        "chatgpt-web",
        &["http", "headless", "interactive"],
        batch_stub_plugin_js(),
    )
    .await;

    let exe = Some(exe_path.to_string_lossy().to_string());
    let a_timeout = create_web_account(
        &service,
        "chatgpt-web",
        "Takeover Timeout",
        Some(WebBrowserEngine::Chrome),
        exe.clone(),
        Some(cookie_credentials(
            "role",
            "takeover_slow_close",
            "chatgpt.com",
        )),
        false,
    )
    .await;
    let a_ok = create_web_account(
        &service,
        "chatgpt-web",
        "Takeover OK",
        Some(WebBrowserEngine::Chrome),
        exe,
        Some(cookie_credentials("role", "takeover_ok", "chatgpt.com")),
        false,
    )
    .await;

    // 1. BackgroundSilent trigger must never pop any interactive window.
    let silent = service
        .sync_web_accounts_with_context(
            WebAccountsSyncParams {
                account_ids: vec![a_timeout.account.id.clone(), a_ok.account.id.clone()],
                site_id: None,
                mode: ConversationSyncMode::Incremental,
                allow_interactive: Some(true),
            },
            WebSyncTrigger::BackgroundSilent,
            None,
        )
        .await
        .expect("silent batch completes");
    assert_eq!(silent.needs_reauth_count, 2);
    assert!(
        !host
            .launches()
            .iter()
            .any(|l| matches!(l.mode, BrowserLaunchMode::Interactive { .. })),
        "BackgroundSilent must NEVER launch interactive window"
    );

    // 2. ManualInteractive with timeout on 1st account skips it and finishes 2nd account.
    let manual = service
        .sync_web_accounts_with_context(
            WebAccountsSyncParams {
                account_ids: vec![a_timeout.account.id.clone(), a_ok.account.id.clone()],
                site_id: None,
                mode: ConversationSyncMode::Incremental,
                allow_interactive: Some(true),
            },
            WebSyncTrigger::ManualInteractive,
            None,
        )
        .await
        .expect("manual batch completes");
    assert_eq!(manual.skipped_count, 1);
    assert_eq!(manual.succeeded_count, 1);
    assert_eq!(
        manual
            .items
            .iter()
            .find(|i| i.account_id == a_timeout.account.id)
            .unwrap()
            .status,
        WebAccountSyncItemStatus::SkippedTimeout
    );
    assert_eq!(
        manual
            .items
            .iter()
            .find(|i| i.account_id == a_ok.account.id)
            .unwrap()
            .status,
        WebAccountSyncItemStatus::Succeeded
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn batch_sync_redacts_secrets_from_stderr_in_task_snapshot() {
    let root = fixture_root("batch-redact");
    let dir = TestDir::new("batch-redact");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(5))).await;

    let leaky_plugin = r#"
process.stderr.write("Cookie: __Host-session=super-secret-batch-cookie\nAuthorization: Bearer secret-batch-jwt\n");
process.exit(1);
"#;
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], leaky_plugin).await;

    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Leaky",
        Some(WebBrowserEngine::Chrome),
        Some(exe_path.to_string_lossy().to_string()),
        Some(cookie_credentials(
            "__Host-session",
            "super-secret-batch-cookie",
            "chatgpt.com",
        )),
        false,
    )
    .await;

    let handle = service
        .start_web_accounts_sync_task(WebAccountsSyncParams {
            account_ids: vec![account.account.id.clone()],
            site_id: None,
            mode: ConversationSyncMode::Incremental,
            allow_interactive: Some(false),
        })
        .expect("start batch task");

    let snapshot = handle
        .wait_until_finished(service.runtime.task_runtime())
        .await
        .expect("batch finished");
    let batch_result: WebAccountsSyncResult =
        serde_json::from_value(snapshot.result.expect("batch result")).expect("decode batch");
    assert_eq!(batch_result.failed_count, 1);
    let msg = batch_result.items[0]
        .error_message
        .as_deref()
        .expect("error message present");
    assert!(!msg.contains("super-secret-batch-cookie"));
    assert!(!msg.contains("secret-batch-jwt"));
    assert!(msg.contains("[REDACTED]"));

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
