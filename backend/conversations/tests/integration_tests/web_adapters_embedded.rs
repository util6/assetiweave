//! Integration tests for ADR-0030 unified `wrappers/web/` and the 4 thin declarative Web drivers
//! (`chatgpt-web`, `doubao-web`, `gemini-web`, `qwen-web`), mirroring every behavioral assertion from
//! `scripts/web-conversation-adapter.test.mjs` plus `read_source_sessions_with_adapter_with_settings`.

use conversations::{
    materialize_cleaning_runtime_scripts_at, read_source_sessions_with_adapter_with_settings,
    run_embedded_js_driver, run_embedded_js_self_test, AdapterSelfTestParams, ConversationAdapter,
    ConversationAdapterKind, ConversationAdapterManifest, ConversationAdapterTrustState,
    ConversationSourceKind, ConversationStream, EmbeddedJsRequest,
};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use tempfile::TempDir;

const WEB_ADAPTER_IDS: [&str; 4] = ["chatgpt-web", "doubao-web", "gemini-web", "qwen-web"];

fn adapters_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters")
}

fn load_driver_manifest(adapter_id: &str) -> (PathBuf, ConversationAdapterManifest) {
    let dir = adapters_root().join("drivers").join(adapter_id);
    let text = fs::read_to_string(dir.join("conversation-adapter.json")).expect("read manifest");
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&text).expect("parse driver manifest");
    (dir, manifest)
}

#[test]
fn web_wrapper_and_drivers_have_zero_duplicated_helpers_and_stay_thin() {
    let wrapper_js =
        fs::read_to_string(adapters_root().join("wrappers/web/wrapper.mjs")).expect("read wrapper");
    assert!(
        !wrapper_js.contains("function executionTextValue"),
        "wrappers/web must reuse cleaning/ rather than duplicating executionTextValue"
    );
    assert!(
        !wrapper_js.contains("function normalizeTerminalText"),
        "wrappers/web must reuse cleaning/ rather than duplicating normalizeTerminalText"
    );
    assert!(
        !wrapper_js.contains("node:"),
        "wrappers/web must contain zero node:* imports"
    );
    assert!(
        wrapper_js.contains("streamJsonArrayItems"),
        "wrappers/web must use host.fs.streamJsonArrayItems"
    );

    for id in WEB_ADAPTER_IDS {
        let driver_path = adapters_root().join("drivers").join(id).join("driver.mjs");
        let code = fs::read_to_string(&driver_path).expect("read driver.mjs");
        let line_count = code.lines().count();
        assert!(
            line_count <= 20,
            "{id}/driver.mjs should be a thin declarative shim (got {line_count} lines)"
        );
        assert!(
            code.contains("../../wrappers/web/wrapper.mjs"),
            "{id}/driver.mjs must delegate to wrappers/web/wrapper.mjs"
        );
    }
}

#[tokio::test]
async fn web_adapter_emits_file_changes_as_independent_diff_cards() {
    let cleaning_dir = TempDir::new().unwrap();
    materialize_cleaning_runtime_scripts_at(cleaning_dir.path()).unwrap();

    for adapter_id in WEB_ADAPTER_IDS {
        let fixture = TempDir::new().unwrap();
        let diff_payload = [
            "diff --git a/src/main.ts b/src/main.ts",
            "--- a/src/main.ts",
            "+++ b/src/main.ts",
            "@@ -1 +1 @@",
            "-old",
            "+new",
            "diff --git a/src/other.ts b/src/other.ts",
            "--- a/src/other.ts",
            "+++ b/src/other.ts",
            "@@ -1 +1 @@",
            "-before",
            "+after",
        ]
        .join("\n");

        fs::write(
            fixture.path().join("sessions.json"),
            json!({
                "sessions": [{
                    "external_id": "session-1",
                    "title": "File change fixture",
                    "turns": [{
                        "external_id": "turn-1",
                        "turn_index": 0,
                        "user_text": "修改入口文件",
                        "parts": [
                            {
                                "role": "tool",
                                "kind": "file_change",
                                "text": diff_payload,
                                "source_execution_id": "call-1",
                                "metadata_json": json!({
                                    "content_card": { "type": "result", "format": "plain" }
                                }).to_string(),
                            },
                            {
                                "role": "tool",
                                "kind": "tool",
                                "text": "{\"ok\":true}",
                                "content_card": {
                                    "schema_version": 1,
                                    "kind": format!("{adapter_id}.result"),
                                    "renderer": "json"
                                }
                            }
                        ]
                    }]
                }]
            })
            .to_string(),
        )
        .unwrap();

        let (driver_dir, manifest) = load_driver_manifest(adapter_id);
        let mut req = EmbeddedJsRequest::for_driver(
            driver_dir,
            "driver.mjs".to_string(),
            "read_session".to_string(),
            json!({ "location": fixture.path() }),
            json!({ "session_id": "session-1" }),
            Some(manifest),
            Duration::from_secs(15),
        );
        req.cleaning_dir = Some(cleaning_dir.path().to_path_buf());

        let result = run_embedded_js_driver(req, None, None)
            .await
            .unwrap_or_else(|e| panic!("{adapter_id} read_session failed: {e}"));
        assert_eq!(result.sessions.len(), 1);
        let parts = &result.sessions[0].turns[0].parts;
        assert_eq!(
            parts.len(),
            3,
            "{adapter_id}: expected 2 split diffs + 1 json card"
        );

        let card0 = parts[0].content_card.as_ref().expect("card 0");
        assert_eq!(card0.kind, format!("{adapter_id}.file-change"));
        assert_eq!(card0.renderer.as_deref(), Some("diff"));
        assert_eq!(parts[0].source_execution_id.as_deref(), Some("call-1"));
        assert!(
            parts[0]
                .text
                .as_deref()
                .unwrap_or("")
                .contains("src/main.ts"),
            "{adapter_id}: first diff must contain src/main.ts"
        );

        let card1 = parts[1].content_card.as_ref().expect("card 1");
        assert_eq!(card1.kind, format!("{adapter_id}.file-change"));
        assert_eq!(card1.renderer.as_deref(), Some("diff"));
        assert!(
            parts[1]
                .text
                .as_deref()
                .unwrap_or("")
                .contains("src/other.ts"),
            "{adapter_id}: second diff must contain src/other.ts"
        );

        let card2 = parts[2].content_card.as_ref().expect("card 2");
        assert_eq!(card2.kind, format!("{adapter_id}.result"));
        assert_eq!(card2.renderer.as_deref(), Some("json"));
    }
}

#[tokio::test]
async fn web_adapter_streams_nested_json_pp17_fingerprints_skills_and_text_budgets() {
    let cleaning_dir = TempDir::new().unwrap();
    materialize_cleaning_runtime_scripts_at(cleaning_dir.path()).unwrap();

    let mut noisy_lines = Vec::with_capacity(1801);
    for i in 0..900 {
        noisy_lines.push(format!("info line {i}: normal output ok"));
    }
    noisy_lines.push("fatal: panic exploded in test".to_string());
    for i in 0..900 {
        noisy_lines.push(format!("tail line {i}: normal output ok"));
    }
    let noisy_log = noisy_lines.join("\n");
    let huge_diff = format!(
        "diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -1 +1 @@\n+{}",
        "d".repeat(32 * 1024)
    );

    for adapter_id in WEB_ADAPTER_IDS {
        let fixture = TempDir::new().unwrap();
        fs::write(
            fixture.path().join("sessions.json"),
            json!({
                "meta": {
                    "nested": {
                        "sessions": "not-root-array",
                        "brace": "{escaped \"quotes\"}"
                    }
                },
                "sessions": [
                    {
                        "external_id": "session-other",
                        "updated_at": "2026-12-20T00:00:00Z",
                        "turns": [{
                            "external_id": "t0",
                            "user_text": "包含 {大括号} 和 \"sessions\" 的文本",
                            "parts": [{ "role": "assistant", "kind": "text", "text": "ok" }]
                        }]
                    },
                    {
                        "external_id": "session-target",
                        "updated_at": "2026-12-27T00:00:00Z",
                        "source_fingerprint": "raw-fp-1",
                        "turns": [{
                            "external_id": "t1",
                            "user_text": "请用 $my-skill 检查日志",
                            "parts": [
                                { "role": "tool", "kind": "tool", "text": noisy_log },
                                { "role": "tool", "kind": "file_change", "text": huge_diff }
                            ]
                        }]
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let (driver_dir, manifest) = load_driver_manifest(adapter_id);

        // 1. list_sessions
        let mut list_req = EmbeddedJsRequest::for_driver(
            driver_dir.clone(),
            "driver.mjs".to_string(),
            "list_sessions".to_string(),
            json!({ "location": fixture.path() }),
            json!({}),
            Some(manifest.clone()),
            Duration::from_secs(15),
        );
        list_req.cleaning_dir = Some(cleaning_dir.path().to_path_buf());
        let list_res = run_embedded_js_driver(list_req, None, None)
            .await
            .unwrap_or_else(|e| panic!("{adapter_id} list_sessions failed: {e}"));
        let desc = list_res
            .session_descriptors
            .iter()
            .find(|d| d.external_id == "session-target")
            .unwrap_or_else(|| panic!("{adapter_id}: missing session-target descriptor"));
        assert!(
            desc.version_token.contains("|pp17:"),
            "{adapter_id}: expected |pp17: fingerprint, got {}",
            desc.version_token
        );
        let suffix = desc.version_token.split("|pp17:").nth(1).unwrap();
        assert_eq!(
            suffix.len(),
            12,
            "{adapter_id}: expected 12-hex policy hash"
        );
        assert!(
            suffix.chars().all(|c| c.is_ascii_hexdigit()),
            "{adapter_id}: expected hex policy hash, got {suffix}"
        );

        // 2. read_session
        let mut read_req = EmbeddedJsRequest::for_driver(
            driver_dir,
            "driver.mjs".to_string(),
            "read_session".to_string(),
            json!({ "location": fixture.path() }),
            json!({ "session_id": "session-target" }),
            Some(manifest),
            Duration::from_secs(15),
        );
        read_req.cleaning_dir = Some(cleaning_dir.path().to_path_buf());
        let read_res = run_embedded_js_driver(read_req, None, None)
            .await
            .unwrap_or_else(|e| panic!("{adapter_id} read_session failed: {e}"));
        assert_eq!(read_res.sessions.len(), 1);
        let session = &read_res.sessions[0];
        assert_eq!(session.external_id, "session-target");
        assert_eq!(
            session.source_fingerprint.as_deref(),
            Some(desc.version_token.as_str()),
            "{adapter_id}: list/read fingerprints must match byte-for-byte"
        );
        assert_eq!(
            session.turns[0].skill_mentions[0].slug, "my-skill",
            "{adapter_id}: expected $my-skill mention"
        );
        let meta0: Value =
            serde_json::from_str(session.turns[0].parts[0].metadata_json.as_deref().unwrap())
                .expect("part 0 metadata_json");
        assert_eq!(
            meta0.get("compacted_for_browsing").and_then(Value::as_bool),
            Some(true),
            "{adapter_id}: noisy 1800-line log must be compacted for browsing"
        );
        assert!(
            session.turns[0].parts[0]
                .text
                .as_deref()
                .unwrap_or("")
                .contains("fatal: panic exploded in test"),
            "{adapter_id}: compacted log must preserve panic signal line"
        );
        assert_eq!(
            session.turns[0].parts[1]
                .text
                .as_deref()
                .unwrap_or("")
                .len(),
            huge_diff.len(),
            "{adapter_id}: 32 KiB+ diff must never be truncated"
        );
    }
}

#[tokio::test]
async fn web_adapter_runs_through_web_bridge_reader_entry_point() {
    let fixture = TempDir::new().unwrap();
    fs::write(
        fixture.path().join("sessions.json"),
        json!({
            "sessions": [{
                "external_id": "web-bridge-s1",
                "title": "Bridge smoke",
                "updated_at": "2026-12-27T01:00:00Z",
                "source_fingerprint": "fp-bridge-1",
                "turns": [{
                    "external_id": "t1",
                    "turn_index": 0,
                    "user_text": "hello via $demo-skill",
                    "parts": [{ "role": "assistant", "kind": "text", "text": "world" }]
                }]
            }]
        })
        .to_string(),
    )
    .unwrap();

    let (driver_dir, manifest) = load_driver_manifest("gemini-web");
    let manifest_path = driver_dir.join("conversation-adapter.json");
    let adapter = ConversationAdapter {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        kind: ConversationAdapterKind::External,
        version: manifest.version.clone(),
        enabled: true,
        manifest_path: Some(manifest_path.to_string_lossy().to_string()),
        executable_path: Some(driver_dir.join("driver.mjs").to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::BuiltIn,
        protocol_version: Some(manifest.protocol_version),
        capabilities: manifest.capabilities.clone(),
        input_kinds: manifest.input_kinds.clone(),
        card_contract_version: manifest.card_contract_version,
        card_kinds: manifest.card_kinds.clone(),
        projection_version: manifest.projection_version,
        app_kind: manifest.app_kind.clone(),
        created_at: "2026-12-27T00:00:00Z".to_string(),
        updated_at: "2026-12-27T00:00:00Z".to_string(),
    };
    let source = ConversationStream {
        id: "src-gemini-web".to_string(),
        adapter_id: "gemini-web".to_string(),
        name: "Gemini Web".to_string(),
        kind: ConversationSourceKind::Directory,
        location: fixture.path().to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-12-27T00:00:00Z".to_string(),
        updated_at: "2026-12-27T00:00:00Z".to_string(),
    };

    // Exact entry point invoked by backend/web_bridge/src/ingest.rs:129
    let sessions =
        read_source_sessions_with_adapter_with_settings(Some(&adapter), &source, &json!({}))
            .await
            .expect("web_bridge reader entry point must work for embedded_js gemini-web");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].external_id, "web-bridge-s1");
    assert_eq!(sessions[0].turns[0].skill_mentions[0].slug, "demo-skill");
}

#[tokio::test]
async fn doubao_web_projects_companion_reasoning_code_result_and_answer_cards() {
    let cleaning_dir = TempDir::new().unwrap();
    materialize_cleaning_runtime_scripts_at(cleaning_dir.path()).unwrap();

    let fixture = TempDir::new().unwrap();
    let sessions_path = fixture.path().join("sessions.json");
    fs::write(
        &sessions_path,
        json!({
            "sessions": [{
                "external_id": "doubao-s1",
                "title": "Doubao companion payload",
                "updated_at": "2026-12-28T01:00:00Z",
                "source_fingerprint": "doubao-fp-1",
                "turns": [{
                    "external_id": "turn-1",
                    "turn_index": 0,
                    "user_text": "解释 Rust 所有权并给出示例",
                    "model": "doubao-1.5-pro",
                    "parts": [
                        {
                            "role": "assistant",
                            "kind": "text",
                            "text": "先梳理所有权三条规则，再给出移动语义代码。",
                            "metadata_json": json!({
                                "content_card": {
                                    "type": "reasoning",
                                    "format": "markdown",
                                    "semantic_role": "reasoning"
                                }
                            }).to_string()
                        },
                        {
                            "role": "assistant",
                            "kind": "code_block",
                            "text": "fn main() { let s = String::from(\"hi\"); println!(\"{s}\"); }",
                            "language": "rust",
                            "metadata_json": json!({
                                "content_card": { "type": "code", "language": "rust" }
                            }).to_string()
                        },
                        {
                            "role": "tool",
                            "kind": "tool",
                            "text": "Doubao search references:\n- [The Rust Book](https://doc.rust-lang.org/book/)",
                            "status": "completed",
                            "metadata_json": json!({
                                "content_card": { "type": "result", "format": "markdown" }
                            }).to_string()
                        },
                        {
                            "role": "assistant",
                            "kind": "text",
                            "text": "每个值在任意时刻只能有一个所有者。",
                            "metadata_json": json!({
                                "content_card": { "type": "answer", "format": "markdown" }
                            }).to_string()
                        }
                    ]
                }]
            }]
        })
        .to_string(),
    )
    .unwrap();

    let (driver_dir, manifest) = load_driver_manifest("doubao-web");
    let mut req = EmbeddedJsRequest::for_driver(
        driver_dir.clone(),
        "driver.mjs".to_string(),
        "read_session".to_string(),
        json!({ "location": fixture.path() }),
        json!({ "session_id": "doubao-s1" }),
        Some(manifest.clone()),
        Duration::from_secs(15),
    );
    req.cleaning_dir = Some(cleaning_dir.path().to_path_buf());

    let result = run_embedded_js_driver(req, None, None)
        .await
        .expect("doubao-web read_session must succeed");
    assert_eq!(result.sessions.len(), 1);
    let parts = &result.sessions[0].turns[0].parts;
    assert_eq!(parts.len(), 4);

    let kinds: Vec<&str> = parts
        .iter()
        .map(|p| p.content_card.as_ref().expect("content_card").kind.as_str())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "doubao-web.reasoning",
            "doubao-web.code",
            "doubao-web.result",
            "doubao-web.answer",
        ]
    );
    for part in parts {
        if let Some(meta_raw) = part.metadata_json.as_deref() {
            let meta: Value = serde_json::from_str(meta_raw).expect("valid metadata_json");
            assert!(
                meta.get("content_card").is_none() && meta.get("contentCard").is_none(),
                "legacy metadata.content_card must be stripped by cleaning pipeline: {meta_raw}"
            );
        }
    }

    // Verify web_bridge reader entry point
    let adapter = ConversationAdapter {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        kind: ConversationAdapterKind::External,
        version: manifest.version.clone(),
        enabled: true,
        manifest_path: Some(
            driver_dir
                .join("conversation-adapter.json")
                .to_string_lossy()
                .to_string(),
        ),
        executable_path: Some(driver_dir.join("driver.mjs").to_string_lossy().to_string()),
        content_hash: None,
        trusted_hash: None,
        trust_state: ConversationAdapterTrustState::BuiltIn,
        protocol_version: Some(manifest.protocol_version),
        capabilities: manifest.capabilities.clone(),
        input_kinds: manifest.input_kinds.clone(),
        card_contract_version: manifest.card_contract_version,
        card_kinds: manifest.card_kinds.clone(),
        projection_version: manifest.projection_version,
        app_kind: manifest.app_kind.clone(),
        created_at: "2026-12-28T00:00:00Z".to_string(),
        updated_at: "2026-12-28T00:00:00Z".to_string(),
    };
    let source = ConversationStream {
        id: "src-doubao-web".to_string(),
        adapter_id: "doubao-web".to_string(),
        name: "Doubao Web".to_string(),
        kind: ConversationSourceKind::Directory,
        location: fixture.path().to_string_lossy().to_string(),
        config_json: None,
        created_at: "2026-12-28T00:00:00Z".to_string(),
        updated_at: "2026-12-28T00:00:00Z".to_string(),
    };
    let bridged =
        read_source_sessions_with_adapter_with_settings(Some(&adapter), &source, &json!({}))
            .await
            .expect("web_bridge reader entry point must work for embedded_js doubao-web");
    assert_eq!(bridged.len(), 1);
    assert_eq!(bridged[0].external_id, "doubao-s1");

    // Verify ADR-0030 offline self-test engine
    let report = run_embedded_js_self_test(AdapterSelfTestParams {
        plugin_dir: driver_dir,
        source: Some(sessions_path),
        session_id: Some("doubao-s1".to_string()),
        cleaning_dir: Some(cleaning_dir.path().to_path_buf()),
        timeout: Some(Duration::from_secs(15)),
    });
    assert!(report.ok, "doubao-web self-test failed: {:?}", report);
    for expected in [
        "doubao-web.answer",
        "doubao-web.code",
        "doubao-web.reasoning",
        "doubao-web.result",
    ] {
        assert!(
            report.card_kinds_seen.iter().any(|k| k == expected),
            "expected {expected} in card_kinds_seen: {:?}",
            report.card_kinds_seen
        );
    }
}
