use super::super::manifest::resolve_web_plugin_v2_manifest;
use super::*;
use crate::backend::domain::{
    AccountAuthType, AccountCredentialSnapshot, ConversationAdapter, ConversationAdapterKind,
    ConversationAdapterTrustState, ConversationSourceKind,
};
use std::sync::Mutex;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "assetiweave-web-plugin-runner-{tag}-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("create runner fixture dir");
    dir
}

fn write_stub_v2_plugin(dir: &Path) -> ConversationAdapter {
    let plugin_script = r#"
const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);
sdk.runPlugin(async (input) => {
  sdk.emitProgress({ stage: "auth_verify", message: "checking", current: 1, total: 2 });
  if (input.action === "whoami") {
    sdk.emitIdentity({
      account_identifier: "user@example.com",
      display_name: "Example User",
      avatar_url: "https://example.com/avatar.png",
      expires_at: "2026-12-31T00:00:00Z"
    });
    sdk.emitCredentialsUpdated({
      cookies: [{ name: "sid", value: "fresh-sid", domain: "example.com", http_only: true, secure: true }],
      user_agent: "Mozilla/5.0 SDK",
      extra: { rotated: true }
    });
    return { status: "ok" };
  }
  if (input.action === "sync" && input.mode === "http") {
    sdk.emitNeedInteractive({
      reason: "challenge",
      target_url: "https://example.com/challenge",
      message: "CF Turnstile"
    });
    return { status: "error", error_code: "challenge_required", error_message: "CF Turnstile" };
  }
  return {
    status: "ok",
    cursor: { since: "2026-11-26T00:00:00Z" },
    sessions: [{
      external_id: "sess-1",
      title: "Hello",
      turns: [{
        turn_index: 0,
        user_text: "hi",
        parts: [{ role: "assistant", kind: "text", text: "hello back" }]
      }]
    }]
  };
});
"#;
    std::fs::write(dir.join("plugin.cjs"), plugin_script).unwrap();
    let manifest_path = dir.join("conversation-adapter.json");
    std::fs::write(
        &manifest_path,
        serde_json::json!({
            "schema_version": 1,
            "id": "stub-web",
            "name": "Stub Web",
            "version": "1.0.0",
            "protocol_version": 1,
            "runtime": { "type": "node", "entry": "plugin.cjs", "version": ">=20" },
            "capabilities": ["web_records", "read_session", "login", "whoami", "sync"],
            "input_kinds": ["directory"],
            "web_plugin_protocol": 2,
            "site_url": "https://example.com/",
            "target_domains": ["example.com"]
        })
        .to_string(),
    )
    .unwrap();
    ConversationAdapter {
        id: "stub-web".to_string(),
        name: "Stub Web".to_string(),
        kind: ConversationAdapterKind::External,
        version: "1.0.0".to_string(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: None,
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::Trusted,
        protocol_version: Some(1),
        capabilities: vec!["web_records".to_string(), "read_session".to_string()],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: None,
        card_kinds: Vec::new(),
        projection_version: Some(1),
        created_at: "2026-11-25T00:00:00Z".to_string(),
        updated_at: "2026-11-25T00:00:00Z".to_string(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_real_node_plugin_using_shared_sdk_for_whoami_and_sync() {
    let root = temp_dir("real-node");
    let pkg_dir = root.join("pkg");
    let work_dir = root.join("work");
    let common_dir = root.join("common");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    let adapter = write_stub_v2_plugin(&pkg_dir);
    let manifest = resolve_web_plugin_v2_manifest(Some(&adapter), None)
        .unwrap()
        .expect("v2 manifest");
    let creds = AccountCredentialSnapshot::new(AccountAuthType::CookieJar);

    let seen_events = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_clone = Arc::clone(&seen_events);
    let sink: WebPluginV2EventSink = Arc::new(move |event| {
        let label = match &event {
            WebPluginV2Event::Identity(_) => "identity",
            WebPluginV2Event::CredentialsUpdated(_) => "credentials_updated",
            WebPluginV2Event::NeedInteractive(_) => "need_interactive",
            WebPluginV2Event::Progress(_) => "progress",
            WebPluginV2Event::Result(_) => "result",
        };
        seen_clone.lock().unwrap().push(label.to_string());
        Box::pin(async { Ok(()) })
    });

    let whoami = run_web_plugin_v2(WebPluginV2RunOptions {
        manifest: &manifest,
        action: WebPluginAction::Whoami,
        mode: WebPluginMode::Http,
        account_id: "acc-1",
        site_id: "stub-web",
        target_url: None,
        cdp_endpoint: None,
        credentials: Some(&creds),
        cursor: None,
        work_dir: &work_dir,
        common_runtime_dir: Some(&common_dir),
        settings: &serde_json::json!({}),
        timeout: Some(Duration::from_secs(15)),
        cancellation: None,
        event_sink: Some(sink),
    })
    .await
    .expect("whoami succeeds");

    assert!(whoami.is_ok());
    assert_eq!(
        whoami
            .identity
            .as_ref()
            .and_then(|i| i.account_identifier.as_deref()),
        Some("user@example.com")
    );
    assert_eq!(
        whoami.credentials_updated.as_ref().map(|c| c.cookies.len()),
        Some(1)
    );
    assert_eq!(
        *seen_events.lock().unwrap(),
        vec!["progress", "identity", "credentials_updated", "result"]
    );

    let http_sync = run_web_plugin_v2(WebPluginV2RunOptions {
        manifest: &manifest,
        action: WebPluginAction::Sync,
        mode: WebPluginMode::Http,
        account_id: "acc-1",
        site_id: "stub-web",
        target_url: None,
        cdp_endpoint: None,
        credentials: Some(&creds),
        cursor: None,
        work_dir: &work_dir,
        common_runtime_dir: Some(&common_dir),
        settings: &serde_json::json!({}),
        timeout: Some(Duration::from_secs(15)),
        cancellation: None,
        event_sink: None,
    })
    .await
    .expect("http sync runs");
    assert!(!http_sync.is_ok());
    assert!(http_sync.need_interactive.is_some());

    let interactive_sync = run_web_plugin_v2(WebPluginV2RunOptions {
        manifest: &manifest,
        action: WebPluginAction::Sync,
        mode: WebPluginMode::Interactive,
        account_id: "acc-1",
        site_id: "stub-web",
        target_url: Some("https://example.com/challenge"),
        cdp_endpoint: Some("http://127.0.0.1:9999"),
        credentials: Some(&creds),
        cursor: None,
        work_dir: &work_dir,
        common_runtime_dir: Some(&common_dir),
        settings: &serde_json::json!({}),
        timeout: Some(Duration::from_secs(15)),
        cancellation: None,
        event_sink: None,
    })
    .await
    .expect("interactive sync runs");
    assert!(interactive_sync.is_ok());
    assert_eq!(interactive_sync.sessions.as_ref().map(|s| s.len()), Some(1));

    let _ = std::fs::remove_dir_all(&root);
}
