use super::*;
use crate::model::ConversationSourceKind;
use uuid::Uuid;

fn test_manifest(id: &str) -> ConversationAdapterManifest {
    ConversationAdapterManifest {
        schema_version: 1,
        id: id.to_string(),
        name: "Test Driver".to_string(),
        version: "1.0.0".to_string(),
        protocol_version: 1,
        command: Vec::new(),
        runtime: Some(crate::adapters::runner::types::ConversationAdapterRuntime {
            kind: crate::adapters::runner::types::ConversationAdapterRuntimeKind::EmbeddedJs,
            entry: "driver.mjs".to_string(),
            args: Vec::new(),
            version: None,
        }),
        capabilities: vec![
            "probe".to_string(),
            "list_sessions".to_string(),
            "read_session".to_string(),
        ],
        input_kinds: vec![ConversationSourceKind::Live],
        card_contract_version: Some(1),
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: Some(id.to_string()),
        target_domains: Vec::new(),
        site_url: None,
        kind: Some(crate::adapters::runner::types::ConversationAdapterPluginKind::Driver),
        wraps: Vec::new(),
        raw_session_schema: Some(1),
        read_roots: Vec::new(),
    }
}

#[tokio::test]
async fn warm_sync_session_reuses_runtime_passes_bindings_and_recovers_after_error() {
    let root = std::env::temp_dir().join(format!("aiw-warm-sync-{}", Uuid::new_v4()));
    let driver_dir = root.join("drivers/demo");
    let wrapper_dir = root.join("wrappers/fakewrap");
    let cleaning_dir = root.join("cleaning");
    fs::create_dir_all(&driver_dir).unwrap();
    fs::create_dir_all(&wrapper_dir).unwrap();
    cleaning_runtime::materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();

    fs::write(
        driver_dir.join("driver.mjs"),
        r#"
let calls = 0;
export const bindings = Object.freeze({ fakewrap: { tag: "from-driver" } });
export function probe() { return { ok: true }; }
export function listSessions() {
  return {
    snapshot_complete: true,
    descriptors: [
      { external_id: "s1", version_token: "v1" },
      { external_id: "bad", version_token: "v1" },
      { external_id: "s2", version_token: "v1" },
    ],
  };
}
export function readSession(_host, _source, params) {
  calls += 1;
  if (params.session_id === "bad") throw new Error("boom");
  return {
    sessions: [{
      external_id: params.session_id,
      adapter_id: "demo",
      title: `calls=${calls}`,
      source_fingerprint: "v1",
      turns: [{ external_id: "t0", turn_index: 0, user_text: "hi", parts: [{ role: "assistant", kind: "text", text: "ok" }] }],
    }],
    skipped_sessions: [],
  };
}
"#,
    )
    .unwrap();

    fs::write(
        wrapper_dir.join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "fakewrap",
  "name": "Fake Overlay",
  "version": "0.1.0",
  "protocol_version": 1,
  "kind": "wrapper",
  "wraps": ["demo"],
  "runtime": { "type": "embedded_js", "entry": "wrapper.mjs" },
  "capabilities": ["probe", "list_sessions", "read_session"],
  "input_kinds": ["live"]
}"#,
    )
    .unwrap();
    fs::write(
        wrapper_dir.join("wrapper.mjs"),
        r#"
let seenTag = null;
export function collectClaimedNativeIds(_host, _driverId, _source, ctx) {
  seenTag = ctx?.binding?.tag ?? null;
  return ["claimed-1"];
}
export function listSessions() {
  return {
    descriptors: [{ external_id: "claimed-1", version_token: "vw1" }],
    snapshot_complete: true,
  };
}
export function readSession(_host, _source, params) {
  return {
    sessions: [{
      external_id: params.session_id,
      adapter_id: "wrong-owner",
      title: `tag=${seenTag}`,
      source_fingerprint: "vw1",
      turns: [{ external_id: "t0", turn_index: 0, user_text: "wrap", parts: [{ role: "assistant", kind: "text", text: "ok" }] }],
    }],
    skipped_sessions: [],
  };
}
"#,
    )
    .unwrap();

    let session = EmbeddedJsSyncSession::spawn(SyncSessionConfig {
        manifest_dir: driver_dir,
        entry: "driver.mjs".to_string(),
        manifest: test_manifest("demo"),
        source: json!({ "location": root.to_string_lossy(), "config": {} }),
        cleaning_dir: Some(cleaning_dir),
        wrappers_dir: Some(root.join("wrappers")),
        continuation_rules_override: None,
        memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
        max_stack_size_bytes: DEFAULT_MAX_STACK_SIZE_BYTES,
        cancellation: None,
        progress: None,
    })
    .unwrap();

    let listed = session
        .call(
            "list_sessions".to_string(),
            json!({}),
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert_eq!(listed.session_descriptors.len(), 4);

    let s1 = session
        .call(
            "read_session".to_string(),
            json!({ "session_id": "s1" }),
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert_eq!(s1.sessions[0].title.as_deref(), Some("calls=1"));

    // Claimed session routes to wrapper, receives `ctx.binding`, and forces attribution to `demo`.
    let w1 = session
        .call(
            "read_session".to_string(),
            json!({ "session_id": "claimed-1" }),
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert!(
        w1.warnings
            .iter()
            .any(|w| w.contains("forced to target driver demo")),
        "expected attribution rewrite warning, got {:?}",
        w1.warnings
    );
    assert_eq!(w1.sessions[0].title.as_deref(), Some("tag=from-driver"));

    // Error triggers runtime rebuild; next call succeeds with a fresh module state (`calls=1`).
    assert!(session
        .call(
            "read_session".to_string(),
            json!({ "session_id": "bad" }),
            Duration::from_secs(10)
        )
        .await
        .is_err());
    let s2 = session
        .call(
            "read_session".to_string(),
            json!({ "session_id": "s2" }),
            Duration::from_secs(10),
        )
        .await
        .unwrap();
    assert_eq!(s2.sessions[0].title.as_deref(), Some("calls=1"));

    let _ = fs::remove_dir_all(&root);
}
