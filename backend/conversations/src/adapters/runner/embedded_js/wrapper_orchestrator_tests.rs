use super::*;
use crate::adapters::runner::external_manifest::validate_manifest_shape;
use crate::model::{ConversationAdapterKind, ConversationSourceKind};
use tempfile::TempDir;

fn write_manifest(dir: &Path, value: JsonValue) -> PathBuf {
    fs::create_dir_all(dir).expect("create dir");
    let path = dir.join("conversation-adapter.json");
    fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).expect("write manifest");
    path
}

fn driver_manifest_json(id: &str) -> JsonValue {
    json!({
        "schema_version": 1,
        "id": id,
        "name": format!("Driver {id}"),
        "version": "0.1.0",
        "protocol_version": 1,
        "kind": "driver",
        "raw_session_schema": 1,
        "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["directory", "sqlite"],
        "card_contract_version": 1,
        "card_kinds": []
    })
}

fn wrapper_manifest_json(id: &str, wraps: Vec<&str>) -> JsonValue {
    json!({
        "schema_version": 1,
        "id": id,
        "name": format!("Wrapper {id}"),
        "version": "0.1.0",
        "protocol_version": 1,
        "kind": "wrapper",
        "raw_session_schema": 1,
        "wraps": wraps,
        "runtime": { "type": "embedded_js", "entry": "wrapper.mjs" },
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["directory", "sqlite"],
        "card_contract_version": 1,
        "card_kinds": []
    })
}

fn adapter_row(
    id: &str,
    manifest_path: &Path,
    enabled: bool,
    trust_state: ConversationAdapterTrustState,
) -> ConversationAdapter {
    ConversationAdapter {
        id: id.to_string(),
        name: id.to_string(),
        kind: ConversationAdapterKind::External,
        version: "0.1.0".to_string(),
        enabled,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: None,
        content_hash: Some("hash-1".to_string()),
        trusted_hash: Some("hash-1".to_string()),
        trust_state,
        protocol_version: Some(1),
        capabilities: vec![
            "probe".to_string(),
            "list_sessions".to_string(),
            "read_session".to_string(),
        ],
        input_kinds: vec![ConversationSourceKind::Directory],
        card_contract_version: Some(1),
        card_kinds: Vec::new(),
        projection_version: Some(1),
        app_kind: None,
        created_at: "2026-12-27T00:00:00Z".to_string(),
        updated_at: "2026-12-27T00:00:00Z".to_string(),
    }
}

#[test]
fn wrapper_manifest_validation_enforces_wraps_constraints() {
    let valid_wrapper: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("t3code", vec!["codex", "opencode"])).unwrap();
    assert!(validate_manifest_shape(&valid_wrapper).is_ok());

    let empty_wraps: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("t3code", vec![])).unwrap();
    assert!(validate_manifest_shape(&empty_wraps).is_err());

    let self_wrap: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("my-wrap", vec!["my-wrap"])).unwrap();
    assert!(validate_manifest_shape(&self_wrap).is_err());

    let wraps_t3code: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("other-wrap", vec!["t3code"])).unwrap();
    assert!(validate_manifest_shape(&wraps_t3code).is_err());

    let invalid_target: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("my-wrap", vec!["../escape"])).unwrap();
    assert!(validate_manifest_shape(&invalid_target).is_err());

    let mut driver_with_wraps = driver_manifest_json("codex");
    driver_with_wraps["wraps"] = json!(["opencode"]);
    let driver_manifest: ConversationAdapterManifest =
        serde_json::from_value(driver_with_wraps).unwrap();
    assert!(validate_manifest_shape(&driver_manifest).is_err());
}

#[test]
fn wrapper_rejects_t3code_as_standalone_stream_channel() {
    let wrapper_manifest: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("t3code", vec!["codex"])).unwrap();
    assert!(ensure_not_wrapper_stream_id("t3code", None).is_err());
    assert!(ensure_not_wrapper_stream_id("custom-wrapper", Some(&wrapper_manifest)).is_err());
    assert!(ensure_not_wrapper_stream_id("codex", None).is_ok());
}

#[test]
fn wrapper_discovery_filters_trust_enabled_and_sorts_deterministically() {
    let temp = TempDir::new().unwrap();
    let w_zeta = temp.path().join("wrappers/zeta");
    let w_alpha = temp.path().join("wrappers/alpha");
    let w_untrusted = temp.path().join("wrappers/beta-untrusted");
    let w_disabled = temp.path().join("wrappers/gamma-disabled");
    let w_other = temp.path().join("wrappers/delta-other");

    let p_zeta = write_manifest(&w_zeta, wrapper_manifest_json("zeta", vec!["codex"]));
    let p_alpha = write_manifest(&w_alpha, wrapper_manifest_json("alpha", vec!["codex"]));
    let p_untrusted = write_manifest(
        &w_untrusted,
        wrapper_manifest_json("beta-untrusted", vec!["codex"]),
    );
    let p_disabled = write_manifest(
        &w_disabled,
        wrapper_manifest_json("gamma-disabled", vec!["codex"]),
    );
    let p_other = write_manifest(
        &w_other,
        wrapper_manifest_json("delta-other", vec!["opencode"]),
    );

    let candidates = vec![
        adapter_row(
            "zeta",
            &p_zeta,
            true,
            ConversationAdapterTrustState::Trusted,
        ),
        adapter_row(
            "beta-untrusted",
            &p_untrusted,
            true,
            ConversationAdapterTrustState::Untrusted,
        ),
        adapter_row(
            "gamma-disabled",
            &p_disabled,
            false,
            ConversationAdapterTrustState::Trusted,
        ),
        adapter_row(
            "delta-other",
            &p_other,
            true,
            ConversationAdapterTrustState::BuiltIn,
        ),
        adapter_row(
            "alpha",
            &p_alpha,
            true,
            ConversationAdapterTrustState::BuiltIn,
        ),
    ];

    let active = discover_active_wrappers_for_driver("codex", &candidates).unwrap();
    let ids: Vec<&str> = active.iter().map(|w| w.manifest.id.as_str()).collect();
    assert_eq!(ids, vec!["alpha", "zeta"]);
}

#[tokio::test]
async fn wrapper_orchestrator_dedups_claims_delegates_and_forces_native_attribution() {
    let temp = TempDir::new().unwrap();
    let driver_dir = temp.path().join("drivers/demo-agent");
    let wrapper_a_dir = temp.path().join("wrappers/t3code");
    let wrapper_b_dir = temp.path().join("wrappers/aionui");
    let cleaning_dir = temp.path().join("cleaning");
    cleaning_runtime::materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();

    let driver_manifest: ConversationAdapterManifest =
        serde_json::from_value(driver_manifest_json("demo-agent")).unwrap();
    write_manifest(&driver_dir, driver_manifest_json("demo-agent"));
    fs::write(
        driver_dir.join("driver.mjs"),
        r#"
const NATIVE_SESSIONS = {
  "nat-1": {
    external_id: "nat-1",
    title: "Wrapped Native 1",
    source_fingerprint: "fp-nat-1",
    turns: [{ external_id: "t1", turn_index: 0, user_text: "from native 1", parts: [{ role: "assistant", kind: "text", text: "ok 1" }] }],
  },
  "nat-2": {
    external_id: "nat-2",
    title: "Standalone Native 2",
    source_fingerprint: "fp-nat-2",
    turns: [{ external_id: "t1", turn_index: 0, user_text: "from native 2", parts: [{ role: "assistant", kind: "text", text: "ok 2" }] }],
  },
};

export function readNativeSession(_host, ref) {
  return NATIVE_SESSIONS[ref.nativeSessionId] || null;
}

export function readSession(_host, _source, params) {
  const claimed = new Set(params?.claimed_native_ids || []);
  const sessions = [];
  for (const [id, session] of Object.entries(NATIVE_SESSIONS)) {
    if (claimed.has(id)) continue;
    sessions.push(JSON.parse(JSON.stringify(session)));
  }
  return { sessions };
}
"#,
    )
    .unwrap();

    let wrapper_t3_manifest: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("t3code", vec!["demo-agent"])).unwrap();
    write_manifest(
        &wrapper_a_dir,
        wrapper_manifest_json("t3code", vec!["demo-agent"]),
    );
    fs::write(
        wrapper_a_dir.join("wrapper.mjs"),
        r#"
export function collectClaimedNativeIds(_host, targetDriverId) {
  return targetDriverId === "demo-agent" ? ["nat-1"] : [];
}
export function readSession(_host, _source, _params, delegate) {
  const native = delegate.readNativeSession("nat-1");
  return {
    sessions: [{
      ...native,
      external_id: "t3code:thread-1",
      adapter_id: "t3code",
      execution_origin: "demo-agent-t3code",
    }],
  };
}
"#,
    )
    .unwrap();

    let wrapper_aion_manifest: ConversationAdapterManifest =
        serde_json::from_value(wrapper_manifest_json("aionui", vec!["demo-agent"])).unwrap();
    write_manifest(
        &wrapper_b_dir,
        wrapper_manifest_json("aionui", vec!["demo-agent"]),
    );
    fs::write(
        wrapper_b_dir.join("wrapper.mjs"),
        r#"
export function collectClaimedNativeIds() { return []; }
export function readSession() { return { sessions: [] }; }
"#,
    )
    .unwrap();

    let wrapped = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest,
            driver_dir,
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![
                ActiveWrapperPackage {
                    manifest: wrapper_t3_manifest,
                    manifest_dir: wrapper_a_dir,
                    entry: "wrapper.mjs".to_string(),
                },
                ActiveWrapperPackage {
                    manifest: wrapper_aion_manifest,
                    manifest_dir: wrapper_b_dir,
                    entry: "wrapper.mjs".to_string(),
                },
            ],
            method: "read_session".to_string(),
            source: json!({ "location": temp.path() }),
            params: json!({}),
            timeout: Duration::from_secs(10),
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            max_stack_size_bytes: DEFAULT_MAX_STACK_SIZE_BYTES,
            allowed_roots: vec![temp.path().to_path_buf()],
            cleaning_dir: Some(cleaning_dir),
            continuation_rules_override: None,
        },
        None,
        None,
    )
    .await
    .expect("wrapped run should succeed");

    // Deterministic wrapper order: aionui before t3code.
    assert_eq!(wrapped.active_wrapper_ids, vec!["aionui", "t3code"]);
    // Claimed native session nat-1 was skipped by native driver.
    assert!(wrapped.claimed_native_ids.contains("nat-1"));
    assert_eq!(wrapped.attributed_sessions.len(), 2);

    let ids: Vec<&str> = wrapped
        .attributed_sessions
        .iter()
        .map(|s| s.session.external_id.as_str())
        .collect();
    assert_eq!(ids, vec!["nat-2", "t3code:thread-1"]);

    // Hard attribution invariant: EVERY session (even wrapper-emitted claiming "t3code")
    // is forced to target driver "demo-agent".
    for attr in &wrapped.attributed_sessions {
        assert_eq!(attr.adapter_id, "demo-agent");
    }
    assert!(
        wrapped
            .run_result
            .warnings
            .iter()
            .any(|w| w.contains("forced to target driver demo-agent")),
        "expected warning when wrapper emitted adapter_id=t3code: {:?}",
        wrapped.run_result.warnings
    );
}
