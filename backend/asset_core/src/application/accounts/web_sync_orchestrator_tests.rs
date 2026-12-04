use super::super::test_support::{
    cookie_credentials, count_web_records, create_web_account, fixture_root,
    locked_fake_host_with_exec, open_service_with_fake_browser, seed_v2_site_adapter, TENANT,
};
use super::*;
use crate::backend::application::{ConversationSyncMode, ConversationSyncParams};
use crate::backend::domain::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState,
    ConversationSourceKind, WebBrowserEngine,
};
use crate::backend::infrastructure::browser_host::test_support::TestDir;
use crate::backend::infrastructure::browser_host::{BrowserEngine, BrowserLaunchMode};
use std::fs;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread")]
async fn sync_conversations_dispatches_v2_l1_l2_l3_takeover_and_persists_sessions_and_cursor() {
    let root = fixture_root("orch-l1-l2-l3");
    let dir = TestDir::new("orch-l1-l2-l3");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    let plugin_js = r#"
const fs = require("node:fs");
const path = require("node:path");
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  const tracePath = path.join(input.work_dir, "modes.log");
  fs.appendFileSync(tracePath, `${input.mode}\n`);
  if (input.mode === "http") {
    return { status: "error", error_code: "http_403", error_message: "blocked" };
  }
  if (input.mode === "headless") {
    sdk.emitNeedInteractive({
      reason: "challenge",
      target_url: "https://chatgpt.com/c/challenge",
      message: "Cloudflare Turnstile"
    });
    return { status: "error", error_code: "challenge_required", error_message: "CF" };
  }
  if (input.mode === "interactive") {
    sdk.emitIdentity({
      account_identifier: "takeover-sync@openai.com",
      display_name: "Synced User"
    });
    sdk.emitCredentialsUpdated({
      cookies: [
        { name: "session", value: "s1", domain: "chatgpt.com", http_only: true, secure: true },
        { name: "cf_clearance", value: "cf-fresh", domain: "chatgpt.com", http_only: true, secure: true }
      ],
      user_agent: "Mozilla/5.0 Interactive"
    });
    return {
      status: "ok",
      cursor: { since: "2026-11-26T10:00:00Z" },
      sessions: [{
        external_id: "conv-takeover-1",
        title: "Takeover Synced Chat",
        turns: [{
          turn_index: 0,
          user_text: "hello",
          parts: [{ role: "assistant", kind: "text", text: "world" }]
        }]
      }]
    };
  }
  return { status: "error", error_code: "unexpected_mode" };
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
        "My ChatGPT",
        Some(WebBrowserEngine::Chrome),
        Some(exe_path.to_string_lossy().to_string()),
        Some(cookie_credentials("session", "s0", "chatgpt.com")),
        false,
    )
    .await;
    let web_sync = account.web_sync.clone().unwrap();

    let sync_result = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(web_sync.source_id.clone()),
            adapter_id: None,
            record_kind: Some("web".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .expect("v2 sync succeeds after L3 takeover");

    let launches = host.launches();
    assert_eq!(
        launches.len(),
        2,
        "must launch L2 headless then L3 interactive"
    );
    assert_eq!(launches[0].mode, BrowserLaunchMode::Headless);
    assert_eq!(
        launches[1].mode,
        BrowserLaunchMode::Interactive {
            target_url: "https://chatgpt.com/c/challenge".to_string()
        }
    );
    assert_eq!(host.last_process().terminate_calls(), 1);

    let trace = fs::read_to_string(
        service
            .web_account_work_dir("chatgpt-web", &account.account.id)
            .join("modes.log"),
    )
    .expect("read modes trace");
    assert_eq!(
        trace.lines().collect::<Vec<_>>(),
        vec!["http", "headless", "interactive"]
    );

    assert_eq!(count_web_records(&service, &web_sync.source_id).await, 1);
    assert_eq!(sync_result["results"][0]["session_count"].as_u64(), Some(1));

    let cursor = crate::backend::store::load_conversation_sync_cursor_sqlx(
        service.db.pool(),
        TENANT,
        &web_sync.source_id,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        cursor.last_synced_at.is_some(),
        "save_source_sync_cursor must preserve last_synced_at written by import"
    );
    let source = load_conversation_stream_sqlx(service.db.pool(), TENANT, &web_sync.source_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        load_source_sync_cursor(&source),
        Some(serde_json::json!({ "since": "2026-11-26T10:00:00Z" }))
    );

    let reloaded = service.get_account(&account.account.id).await.unwrap();
    assert_eq!(reloaded.account.status, AccountStatus::Active);
    assert_eq!(
        reloaded.account.account_identifier.as_deref(),
        Some("takeover-sync@openai.com")
    );
    let stored = service
        .account_credential_store()
        .read(&account.account.id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.cookie_jar.unwrap().cookies.len(), 2);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn legacy_harvester_json_source_remains_backwards_compatible() {
    let root = fixture_root("legacy-harvester");
    let dir = TestDir::new("legacy-harvester");
    let (host, _) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service = open_service_with_fake_browser(&root, host.clone(), None).await;

    let legacy_dir = root.join("legacy-thirdparty-web");
    fs::create_dir_all(legacy_dir.join("output")).unwrap();
    fs::write(
        legacy_dir.join("adapter.js"),
        r#"
const fs = require("node:fs");
const input = fs.readFileSync(0, "utf8").trim();
const req = input ? JSON.parse(input) : {};
if (req.method === "probe") {
  process.stdout.write(JSON.stringify({ type: "complete", item: { ok: true } }) + "\n");
} else if (req.method === "list_sessions") {
  process.stdout.write(JSON.stringify({
    type: "item",
    item: {
      kind: "session_descriptor",
      external_id: "legacy-1",
      updated_at: "2026-11-26T00:00:00Z",
      version_token: "legacy-v1"
    }
  }) + "\n");
  process.stdout.write(JSON.stringify({
    type: "complete",
    item: { session_count: 1, snapshot_complete: true }
  }) + "\n");
} else if (req.method === "read_session") {
  process.stdout.write(JSON.stringify({
    type: "item",
    item: {
      kind: "session",
      session: {
        external_id: "legacy-1",
        title: "Legacy Web",
        source_fingerprint: "legacy-v1",
        turns: [{ turn_index: 0, user_text: "legacy hi", parts: [{ role: "assistant", kind: "text", text: "legacy ok" }] }]
      }
    }
  }) + "\n");
  process.stdout.write(JSON.stringify({ type: "complete", item: { session_count: 1 } }) + "\n");
}
"#,
    )
    .unwrap();
    let manifest_path = legacy_dir.join("conversation-adapter.json");
    fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": "legacy-web",
            "name": "Legacy Web",
            "version": "1.0.0",
            "protocol_version": 1,
            "command": ["adapter.js"],
            "capabilities": ["probe", "list_sessions", "read_session", "web_records"],
            "input_kinds": ["directory"]
        })
        .to_string(),
    )
    .unwrap();
    fs::write(
        legacy_dir.join("harvest.cjs"),
        r#"
const fs = require("node:fs");
const path = require("node:path");
const outDir = path.join(process.env.ASSETIWEAVE_HARVESTER_DIR || process.cwd(), "output");
fs.mkdirSync(outDir, { recursive: true });
fs.writeFileSync(path.join(outDir, "harvester-ran.txt"), process.env.ASSETIWEAVE_HARVESTER_ID || "ok");
"#,
    )
    .unwrap();
    fs::write(
        legacy_dir.join("harvester.json"),
        serde_json::json!({
            "schema_version": 1,
            "id": "legacy-web-harvester",
            "entrypoint": ["harvest.cjs"]
        })
        .to_string(),
    )
    .unwrap();

    let validation = crate::backend::infrastructure::conversations::validate_external_adapter(
        crate::backend::infrastructure::conversations::ExternalAdapterValidateParams {
            manifest_path: manifest_path.to_string_lossy().to_string(),
        },
    )
    .expect("validate legacy adapter");

    let now = Utc::now().to_rfc3339();
    let adapter = ConversationAdapter {
        id: "legacy-web".to_string(),
        name: "Legacy Web".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(validation.executable_path),
        content_hash: Some(validation.content_hash.clone()),
        trusted_hash: Some(validation.content_hash),
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec![
            "probe".to_string(),
            "list_sessions".to_string(),
            "read_session".to_string(),
            "web_records".to_string(),
        ],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    crate::backend::store::upsert_conversation_adapter_sqlx(service.db.pool(), TENANT, &adapter)
        .await
        .unwrap();
    service
        .declare_adapter_plugin_enabled("legacy-web")
        .await
        .unwrap();
    let source = ConversationStream {
        id: "legacy-web-source".to_string(),
        adapter_id: "legacy-web".to_string(),
        name: "Legacy Web Source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: legacy_dir.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    crate::backend::store::upsert_conversation_stream_sqlx(service.db.pool(), TENANT, &source)
        .await
        .unwrap();

    let res = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some("legacy-web-source".to_string()),
            adapter_id: None,
            record_kind: Some("web".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        })
        .await
        .expect("legacy harvester sync succeeds");

    assert_eq!(res["results"][0]["session_count"].as_u64(), Some(1));
    assert_eq!(count_web_records(&service, "legacy-web-source").await, 1);
    assert!(
        legacy_dir
            .join("output")
            .join("harvester-ran.txt")
            .is_file(),
        "legacy harvester.json entrypoint must still execute"
    );
    assert_eq!(host.launch_count(), 0);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn dry_run_does_not_mutate_account_credentials_or_launch_interactive() {
    let root = fixture_root("orch-dry-run");
    let dir = TestDir::new("orch-dry-run");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    let plugin_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  sdk.emitIdentity({
    account_identifier: "mutated@example.com",
    display_name: "MUTATED_BY_DRY_RUN"
  });
  sdk.emitCredentialsUpdated({
    cookies: [{ name: "session", value: "MUTATED_COOKIE", domain: "chatgpt.com", sameSite: "Lax", secure: true }],
    user_agent: "MutatedUA"
  });
  if (input.mode === "http") {
    return { status: "error", error_code: "http_403", error_message: "need headless" };
  }
  return {
    status: "ok",
    cursor: { since: "2026-11-26T12:00:00Z" },
    sessions: [{
      external_id: "conv-dry-1",
      title: "Dry Run Chat",
      turns: [{ turn_index: 0, user_text: "hi", parts: [{ role: "assistant", kind: "text", text: "ok" }] }]
    }]
  };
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

    // Deliberately leave browser_engine unset so we also verify dry_run skips persist_locked_browser_if_unset.
    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Original Name",
        None,
        Some(exe_path.to_string_lossy().to_string()),
        Some(cookie_credentials("session", "original-s0", "chatgpt.com")),
        false,
    )
    .await;
    let web_sync = account.web_sync.clone().unwrap();

    let dry_res = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(web_sync.source_id.clone()),
            adapter_id: None,
            record_kind: Some("web".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: true,
        })
        .await
        .expect("dry_run sync succeeds");
    assert_eq!(dry_res["results"][0]["session_count"].as_u64(), Some(1));
    assert_eq!(count_web_records(&service, &web_sync.source_id).await, 0);

    let reloaded = service.get_account(&account.account.id).await.unwrap();
    assert_eq!(reloaded.account.display_name, "Original Name");
    assert_eq!(reloaded.account.account_identifier, None);
    assert_eq!(reloaded.web_sync.unwrap().browser_engine, None);
    let stored = service
        .account_credential_store()
        .read(&account.account.id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.cookie_jar.unwrap().cookies[0].value, "original-s0");

    // Also verify NeedInteractive under dry_run skips L3 interactive launch and does not mark NeedsReauth.
    let need_interactive_js = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async () => {
  sdk.emitNeedInteractive({
    reason: "challenge",
    target_url: "https://chatgpt.com/challenge",
    message: "Cloudflare challenge"
  });
  return { status: "error", error_code: "challenge_required", error_message: "CF" };
});
"#;
    let adapter_dir = root.join("adapters").join("chatgpt-web");
    fs::write(adapter_dir.join("plugin.cjs"), need_interactive_js).unwrap();
    let launches_before = host.launch_count();
    let err = service
        .sync_conversations(ConversationSyncParams {
            source_id: Some(web_sync.source_id.clone()),
            adapter_id: None,
            record_kind: Some("web".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: true,
        })
        .await
        .expect_err("dry_run with need_interactive returns error without popping L3");
    assert!(err.to_string().contains("Cloudflare challenge"));
    assert_eq!(
        host.launch_count(),
        launches_before + 1,
        "dry_run must only run L2 headless, never L3 interactive"
    );
    assert!(!matches!(
        host.last_launch().mode,
        BrowserLaunchMode::Interactive { .. }
    ));
    let reloaded_after_need = service.get_account(&account.account.id).await.unwrap();
    assert_eq!(reloaded_after_need.account.status, AccountStatus::Active);

    drop(service);
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test(flavor = "multi_thread")]
async fn try_sync_web_account_via_v2_source_propagates_cancellation_promptly() {
    let root = fixture_root("orch-cancel");
    let dir = TestDir::new("orch-cancel");
    let (host, exe_path) = locked_fake_host_with_exec(&dir, BrowserEngine::Chrome);
    let service =
        open_service_with_fake_browser(&root, host.clone(), Some(Duration::from_secs(10))).await;

    let slow_plugin = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async () => {
  await sdk.sleep(4500);
  return { status: "ok", sessions: [] };
});
"#;
    seed_v2_site_adapter(&service, &root, "chatgpt-web", &["http"], slow_plugin).await;

    let account = create_web_account(
        &service,
        "chatgpt-web",
        "Slow Cancel",
        Some(WebBrowserEngine::Chrome),
        Some(exe_path.to_string_lossy().to_string()),
        Some(cookie_credentials("session", "s0", "chatgpt.com")),
        false,
    )
    .await;
    let web_sync = account.web_sync.unwrap();
    let source = load_conversation_stream_sqlx(service.db.pool(), TENANT, &web_sync.source_id)
        .await
        .unwrap()
        .unwrap();

    let token = tokio_util::sync::CancellationToken::new();
    let trigger = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(120)).await;
        trigger.cancel();
    });

    let started = std::time::Instant::now();
    let err = service
        .try_sync_web_account_via_v2_source(
            &source,
            ConversationSyncMode::Incremental,
            false,
            Some(&token),
        )
        .await
        .expect_err("cancelled v2 sync must abort promptly");
    let elapsed = started.elapsed();
    assert!(
        matches!(err, AppError::Cancelled(_)),
        "expected AppError::Cancelled, got {err:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "cancellation took too long: {elapsed:?}"
    );

    drop(service);
    let _ = fs::remove_dir_all(&root);
}
