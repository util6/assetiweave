use super::*;
use crate::adapters::runner::external_scaffold::scaffold_external_adapter;
use crate::adapters::runner::types::{
    ConversationAdapterRuntimeKind, ExternalAdapterScaffoldParams,
};
use std::fs;
use tempfile::TempDir;

fn scaffold_driver(dir: &Path, id: &str) {
    scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: dir.to_string_lossy().to_string(),
        id: id.to_string(),
        name: format!("{id} Test"),
        kind: Some(ConversationAdapterPluginKind::Driver),
        wraps: Vec::new(),
        runtime_type: None,
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .expect("scaffold driver");
}

fn scaffold_wrapper(dir: &Path, id: &str, wraps: Vec<&str>) {
    scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: dir.to_string_lossy().to_string(),
        id: id.to_string(),
        name: format!("{id} Wrapper"),
        kind: Some(ConversationAdapterPluginKind::Wrapper),
        wraps: wraps.into_iter().map(String::from).collect(),
        runtime_type: None,
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .expect("scaffold wrapper");
}

#[test]
fn self_test_passes_on_freshly_scaffolded_driver_and_wrapper() {
    let driver_dir = TempDir::new().expect("driver dir");
    scaffold_driver(driver_dir.path(), "demo-driver");
    let driver_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: driver_dir.path().to_path_buf(),
        source: Some(driver_dir.path().join("fixtures/sample-session.json")),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(driver_report.ok, "expected ok report: {driver_report:?}");
    assert_eq!(driver_report.code, "OK");
    assert_eq!(driver_report.stage, "complete");
    assert_eq!(driver_report.session_count, 1);
    assert_eq!(driver_report.turn_count, 1);
    assert_eq!(driver_report.part_count, 1);
    assert!(driver_report.stages_passed.contains(&"manifest".to_string()));
    assert!(driver_report.stages_passed.contains(&"probe".to_string()));
    assert!(driver_report
        .stages_passed
        .contains(&"list_sessions".to_string()));
    assert!(driver_report
        .stages_passed
        .contains(&"read_session".to_string()));
    assert!(driver_report
        .stages_passed
        .contains(&"before_clean".to_string()));
    assert!(driver_report.stages_passed.contains(&"cleaning".to_string()));
    assert!(driver_report
        .stages_passed
        .contains(&"after_clean".to_string()));
    assert!(driver_report
        .stages_passed
        .contains(&"card_validation".to_string()));
    assert_eq!(
        driver_report.card_kinds_seen,
        vec!["demo-driver.answer".to_string()]
    );

    let wrapper_dir = TempDir::new().expect("wrapper dir");
    scaffold_wrapper(wrapper_dir.path(), "demo-wrapper", vec!["demo-driver"]);
    let wrapper_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: wrapper_dir.path().to_path_buf(),
        source: Some(wrapper_dir.path().join("fixtures/sample-wrapper.json")),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(wrapper_report.ok, "expected ok wrapper: {wrapper_report:?}");
    assert!(wrapper_report
        .stages_passed
        .contains(&"wrapper_contract".to_string()));
}

#[test]
fn self_test_rejects_invalid_renderer_in_manifest_and_runtime_output() {
    let dir = TempDir::new().expect("temp dir");
    scaffold_driver(dir.path(), "bad-renderer");
    let manifest_path = dir.path().join("conversation-adapter.json");
    let mut manifest: JsonValue =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["card_kinds"] = json!([{
        "id": "bad-renderer.widget",
        "semantic_role": "tool",
        "label": "Widget",
        "default_renderer": "react_iframe",
        "allowed_renderers": ["react_iframe"],
        "icon_hint": "tool"
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let manifest_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: dir.path().to_path_buf(),
        source: Some(dir.path().join("fixtures/sample-session.json")),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!manifest_report.ok);
    assert_eq!(manifest_report.stage, "manifest");
    assert_eq!(manifest_report.code, "INVALID_RENDERER");
    assert_eq!(
        manifest_report.file_hint.as_deref(),
        Some("conversation-adapter.json")
    );
    assert!(manifest_report.suggestion.is_some());

    // Now fix manifest and emit an unsupported renderer at runtime in readSession.
    let dir2 = TempDir::new().expect("temp dir 2");
    scaffold_driver(dir2.path(), "rt-renderer");
    let fixture_path = dir2.path().join("fixtures/sample-session.json");
    let mut fixture: JsonValue =
        serde_json::from_str(&fs::read_to_string(&fixture_path).unwrap()).unwrap();
    fixture["turns"][0]["parts"][0]["content_card"]["renderer"] = json!("custom_html");
    fs::write(
        &fixture_path,
        serde_json::to_string_pretty(&fixture).unwrap(),
    )
    .unwrap();

    let rt_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: dir2.path().to_path_buf(),
        source: Some(fixture_path),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!rt_report.ok);
    assert_eq!(rt_report.stage, "card_validation");
    assert_eq!(rt_report.code, "INVALID_RENDERER");
    assert_eq!(rt_report.file_hint.as_deref(), Some("driver.mjs"));
}

#[test]
fn self_test_rejects_invalid_icon_hint_in_manifest() {
    let dir = TempDir::new().expect("temp dir");
    scaffold_driver(dir.path(), "bad-icon");
    let manifest_path = dir.path().join("conversation-adapter.json");
    let mut manifest: JsonValue =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    manifest["card_kinds"] = json!([{
        "id": "bad-icon.checklist",
        "semantic_role": "plan",
        "label": "Checklist",
        "default_renderer": "markdown",
        "allowed_renderers": ["markdown"],
        "icon_hint": "totally-unknown-icon"
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: dir.path().to_path_buf(),
        source: Some(dir.path().join("fixtures/sample-session.json")),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!report.ok);
    assert_eq!(report.stage, "manifest");
    assert_eq!(report.code, "INVALID_ICON_HINT");
    assert!(report.message.contains("totally-unknown-icon"));
    assert!(report.suggestion.as_deref().unwrap_or("").contains("accordion"));
}

#[test]
fn self_test_rejects_missing_fields_and_preserves_js_exception_stack() {
    let missing_dir = TempDir::new().expect("missing field dir");
    scaffold_driver(missing_dir.path(), "missing-prompt");
    let fixture_path = missing_dir.path().join("fixtures/sample-session.json");
    let mut fixture: JsonValue =
        serde_json::from_str(&fs::read_to_string(&fixture_path).unwrap()).unwrap();
    fixture["turns"][0]["user_text"] = json!("   ");
    fs::write(
        &fixture_path,
        serde_json::to_string_pretty(&fixture).unwrap(),
    )
    .unwrap();

    let missing_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: missing_dir.path().to_path_buf(),
        source: Some(fixture_path),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!missing_report.ok);
    assert_eq!(missing_report.stage, "card_validation");
    assert_eq!(missing_report.code, "MISSING_FIELD");

    let boom_dir = TempDir::new().expect("js exception dir");
    scaffold_driver(boom_dir.path(), "boom-driver");
    fs::write(
        boom_dir.path().join("driver.mjs"),
        r#"
export function probe() { return { session_count: 1 }; }
export function listSessions() {
  return { descriptors: [{ external_id: "s1", version_token: "v1" }], snapshot_complete: true };
}
function innerExplode() {
  throw new Error("boom inside innerExplode");
}
export function readSession() {
  innerExplode();
}
"#,
    )
    .unwrap();

    let boom_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: boom_dir.path().to_path_buf(),
        source: Some(boom_dir.path().join("fixtures/sample-session.json")),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!boom_report.ok);
    assert_eq!(boom_report.stage, "read_session");
    assert_eq!(boom_report.code, "JS_EXCEPTION");
    assert!(boom_report.message.contains("boom inside innerExplode"));
    assert!(
        boom_report
            .stack
            .as_deref()
            .is_some_and(|s| s.contains("innerExplode")),
        "expected JS stack trace in report: {boom_report:?}"
    );
}

#[test]
fn self_test_runs_before_clean_and_after_clean_hooks_in_order() {
    let dir = TempDir::new().expect("hooks dir");
    scaffold_driver(dir.path(), "hooks-driver");
    fs::write(
        dir.path().join("driver.mjs"),
        r#"
export function probe() { return { session_count: 1 }; }
export function listSessions() {
  return { descriptors: [{ external_id: "s-hooks", version_token: "v1" }], snapshot_complete: true };
}
export function readSession() {
  return {
    sessions: [{
      external_id: "s-hooks",
      title: "Raw Title",
      project_path: null,
      started_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-01T00:00:01Z",
      source_locator: null,
      source_fingerprint: "hooks:v1",
      turns: [{
        external_id: "t1",
        turn_index: 0,
        user_text: "Check hooks",
        title: null,
        started_at: "2026-01-01T00:00:00Z",
        ended_at: "2026-01-01T00:00:01Z",
        parts: [{
          role: "assistant",
          kind: "text",
          text: "initial",
          language: null, command: null, cwd: null, status: null, exit_code: null,
          content_card: { schema_version: 1, kind: "hooks-driver.answer", semantic_role: "answer", renderer: "markdown" },
          metadata_json: JSON.stringify({ is_final_answer: true })
        }]
      }]
    }],
    skipped_sessions: []
  };
}
export function beforeClean(session) {
  session.turns[0].parts[0].text += " -> before";
  return session;
}
export function afterClean(session) {
  if (!session.turns[0].parts[0].text.includes("-> before")) {
    throw new Error("beforeClean did not run before afterClean");
  }
  session.turns[0].parts[0].text += " -> after";
  return session;
}
"#,
    )
    .unwrap();

    let report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: dir.path().to_path_buf(),
        source: Some(dir.path().join("fixtures/sample-session.json")),
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(report.ok, "expected hooks report ok: {report:?}");
    assert!(report.stages_passed.contains(&"before_clean".to_string()));
    assert!(report.stages_passed.contains(&"cleaning".to_string()));
    assert!(report.stages_passed.contains(&"after_clean".to_string()));
}

#[test]
fn self_test_blocks_non_embedded_js_and_sandbox_imports() {
    let legacy_dir = TempDir::new().expect("legacy dir");
    fs::write(
        legacy_dir.path().join("conversation-adapter.json"),
        r#"{
  "schema_version": 1,
  "id": "legacy-node",
  "name": "Legacy Node",
  "version": "0.1.0",
  "protocol_version": 1,
  "runtime": { "type": "node", "entry": "adapter.mjs", "version": ">=20" },
  "capabilities": ["probe", "list_sessions", "read_session"],
  "input_kinds": ["directory"]
}"#,
    )
    .unwrap();
    fs::write(legacy_dir.path().join("adapter.mjs"), "").unwrap();

    let legacy_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: legacy_dir.path().to_path_buf(),
        source: None,
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!legacy_report.ok);
    assert_eq!(legacy_report.stage, "manifest");
    assert_eq!(legacy_report.code, "UNSUPPORTED_RUNTIME");

    let sandbox_dir = TempDir::new().expect("sandbox dir");
    scaffold_driver(sandbox_dir.path(), "sandbox-bad");
    fs::write(
        sandbox_dir.path().join("driver.mjs"),
        r#"import fs from "node:fs"; export function probe() { return { ok: !!fs }; }"#,
    )
    .unwrap();
    let sandbox_report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: sandbox_dir.path().to_path_buf(),
        source: None,
        session_id: None,
        cleaning_dir: None,
        timeout: None,
    });
    assert!(!sandbox_report.ok);
    assert_eq!(sandbox_report.stage, "load");
    assert_eq!(sandbox_report.code, "SANDBOX_VIOLATION");
}

#[test]
fn scaffold_rejects_non_js_runtimes_and_invalid_wrapper_args() {
    let dir = TempDir::new().expect("temp dir");
    let err = scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: dir.path().to_string_lossy().to_string(),
        id: "py-agent".to_string(),
        name: "Py Agent".to_string(),
        kind: None,
        wraps: Vec::new(),
        runtime_type: Some(ConversationAdapterRuntimeKind::Python),
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .unwrap_err();
    assert!(err.to_string().contains("embedded_js"));

    let err_no_wraps = scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: dir.path().to_string_lossy().to_string(),
        id: "my-wrapper".to_string(),
        name: "My Wrapper".to_string(),
        kind: Some(ConversationAdapterPluginKind::Wrapper),
        wraps: Vec::new(),
        runtime_type: None,
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .unwrap_err();
    assert!(err_no_wraps.to_string().contains("--wraps"));

    let err_reserved = scaffold_external_adapter(ExternalAdapterScaffoldParams {
        directory: dir.path().to_string_lossy().to_string(),
        id: "t3code".to_string(),
        name: "T3 Code".to_string(),
        kind: Some(ConversationAdapterPluginKind::Driver),
        wraps: Vec::new(),
        runtime_type: None,
        runtime_entry: None,
        runtime_version: None,
        dry_run: false,
    })
    .unwrap_err();
    assert!(err_reserved.to_string().contains("t3code"));
}
