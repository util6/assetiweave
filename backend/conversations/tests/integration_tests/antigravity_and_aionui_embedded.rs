//! Integration tests for pure-source `builtin-assets/adapters/drivers/antigravity/`,
//! standalone `builtin-assets/adapters/wrappers/aionui/`, and shared `wrappers/t3code/`.
//!
//! Covers all scenarios from:
//! - `scripts/antigravity-conversation-adapter.test.mjs`
//! - `scripts/antigravity-aionui-overlay.test.mjs`
//! - `scripts/antigravity-t3code-host.test.mjs`
//!
//! Also verifies ADR-0030 T07 invariants (native BLOB + `host.proto.decode`, BigInt timestamps,
//! multi-wrapper deterministic ordering/dedup, and strict `adapter_id = "antigravity"` attribution).

use conversations::{
    ensure_not_wrapper_stream_id, run_embedded_js_driver, run_wrapped_embedded_js,
    validate_conversation_adapter_package_dir, ActiveWrapperPackage, ConversationAdapterManifest,
    ConversationPartKind, EmbeddedJsRequest, WrappedDriverRequest,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

fn antigravity_driver_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../builtin-assets/adapters/drivers/antigravity")
}

fn aionui_wrapper_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/wrappers/aionui")
}

fn t3code_wrapper_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/wrappers/t3code")
}

fn load_driver_manifest() -> ConversationAdapterManifest {
    let text = fs::read_to_string(antigravity_driver_dir().join("conversation-adapter.json"))
        .expect("read antigravity driver manifest");
    serde_json::from_str(&text).expect("parse antigravity driver manifest")
}

fn load_wrapper(dir: PathBuf) -> ActiveWrapperPackage {
    let text =
        fs::read_to_string(dir.join("conversation-adapter.json")).expect("read wrapper manifest");
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&text).expect("parse wrapper manifest");
    ActiveWrapperPackage {
        manifest,
        manifest_dir: dir,
        entry: "wrapper.mjs".to_string(),
    }
}

fn sha256_hex(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    format!("{digest:x}")
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

async fn run_driver(
    method: &str,
    source: Value,
    params: Value,
    extra_allowed_roots: Vec<PathBuf>,
) -> conversations::ExternalAdapterRunResult {
    let manifest = load_driver_manifest();
    let mut req = EmbeddedJsRequest::for_driver(
        antigravity_driver_dir(),
        "driver.mjs".to_string(),
        method.to_string(),
        source,
        params,
        Some(manifest),
        Duration::from_secs(30),
    );
    for root in extra_allowed_roots {
        if !req.allowed_roots.contains(&root) {
            req.allowed_roots.push(root);
        }
    }
    run_embedded_js_driver(req, None, None)
        .await
        .expect("run embedded antigravity driver")
}

async fn run_wrapped(
    wrappers: Vec<ActiveWrapperPackage>,
    method: &str,
    source: Value,
    params: Value,
    extra_allowed_roots: Vec<PathBuf>,
) -> conversations::WrappedRunResult {
    let driver_manifest = load_driver_manifest();
    let req = WrappedDriverRequest {
        driver_manifest,
        driver_dir: antigravity_driver_dir(),
        driver_entry: "driver.mjs".to_string(),
        wrappers,
        method: method.to_string(),
        source,
        params,
        timeout: Duration::from_secs(30),
        memory_limit_bytes: 0,
        max_stack_size_bytes: 0,
        allowed_roots: extra_allowed_roots,
        cleaning_dir: None,
        continuation_rules_override: None,
    };
    run_wrapped_embedded_js(req, None, None)
        .await
        .expect("run wrapped antigravity")
}

fn meta_of(part: &conversations::NormalizedConversationPart) -> Value {
    part.metadata_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .unwrap_or_else(|| json!({}))
}

fn write_transcript(dir: &Path, steps: &[Value]) -> PathBuf {
    fs::create_dir_all(dir).expect("create transcript dir");
    let path = dir.join("transcript_full.jsonl");
    let content = steps
        .iter()
        .map(|s| serde_json::to_string(s).unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&path, content).expect("write transcript");
    path
}

fn write_cli_transcript(home_dir: &Path, session_id: &str, steps: &[Value]) -> PathBuf {
    let logs_dir = home_dir
        .join(".gemini")
        .join("antigravity-cli")
        .join("brain")
        .join(session_id)
        .join(".system_generated")
        .join("logs");
    write_transcript(&logs_dir, steps)
}

fn encode_varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn encode_len_field(field_num: u64, data: &[u8], out: &mut Vec<u8>) {
    encode_varint((field_num << 3) | 2, out);
    encode_varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

fn encode_varint_field(field_num: u64, val: u64, out: &mut Vec<u8>) {
    encode_varint(field_num << 3, out);
    encode_varint(val, out);
}

fn encode_timestamp_field5(sec: u64, nanos: u64) -> Vec<u8> {
    let mut sub1 = Vec::new();
    encode_varint_field(1, sec, &mut sub1);
    if nanos > 0 {
        encode_varint_field(2, nanos, &mut sub1);
    }
    let mut sub5 = Vec::new();
    encode_len_field(1, &sub1, &mut sub5);
    let mut top = Vec::new();
    encode_len_field(5, &sub5, &mut top);
    top
}

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn create_aionui_db(db_path: &Path) -> Connection {
    fs::create_dir_all(db_path.parent().unwrap()).expect("create aionui dir");
    let conn = Connection::open(db_path).expect("open aionui sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE conversations (
          id TEXT PRIMARY KEY NOT NULL,
          user_id TEXT NOT NULL DEFAULT 'u1',
          name TEXT NOT NULL,
          type TEXT NOT NULL,
          extra TEXT NOT NULL DEFAULT '{}',
          model TEXT,
          status TEXT NOT NULL DEFAULT 'finished',
          created_at INTEGER NOT NULL,
          updated_at INTEGER NOT NULL,
          project_id TEXT,
          folder_id TEXT,
          name_source TEXT
        );
        CREATE TABLE acp_session (
          conversation_id TEXT PRIMARY KEY,
          agent_source TEXT NOT NULL DEFAULT 'builtin',
          agent_id TEXT NOT NULL,
          session_id TEXT,
          session_status TEXT NOT NULL DEFAULT 'idle',
          last_active_at INTEGER
        );
        CREATE TABLE projects (
          project_id TEXT PRIMARY KEY NOT NULL,
          name TEXT NOT NULL,
          kind TEXT NOT NULL
        );
        CREATE TABLE project_explorer (
          project_id TEXT NOT NULL,
          folder_id TEXT NOT NULL,
          role TEXT NOT NULL
        );
        CREATE TABLE folders (
          folder_id TEXT PRIMARY KEY NOT NULL,
          resource_uri TEXT NOT NULL
        );
        CREATE TABLE teams (
          id TEXT PRIMARY KEY NOT NULL,
          workspace TEXT NOT NULL
        );
        "#,
    )
    .expect("create aionui schema");
    conn
}

fn create_t3_db(db_path: &Path) -> Connection {
    fs::create_dir_all(db_path.parent().unwrap()).expect("create t3 dir");
    let conn = Connection::open(db_path).expect("open t3 sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE projection_projects (
          project_id TEXT PRIMARY KEY,
          title TEXT NOT NULL,
          workspace_root TEXT NOT NULL,
          scripts_json TEXT NOT NULL DEFAULT '[]',
          created_at TEXT NOT NULL,
          updated_at TEXT NOT NULL,
          deleted_at TEXT
        );
        CREATE TABLE orchestration_v2_projection_threads (
          thread_id TEXT PRIMARY KEY,
          project_id TEXT NOT NULL,
          title TEXT NOT NULL,
          default_provider TEXT NOT NULL,
          runtime_mode TEXT NOT NULL DEFAULT 'full-access',
          interaction_mode TEXT NOT NULL DEFAULT 'default',
          active_provider_thread_id TEXT,
          created_at TEXT NOT NULL,
          updated_at TEXT NOT NULL,
          archived_at TEXT,
          deleted_at TEXT,
          payload_json TEXT NOT NULL,
          provider_instance_id TEXT
        );
        CREATE TABLE orchestration_v2_projection_provider_threads (
          provider_thread_id TEXT PRIMARY KEY,
          thread_id TEXT,
          owner_node_id TEXT,
          provider TEXT NOT NULL,
          provider_session_id TEXT,
          status TEXT NOT NULL DEFAULT 'idle',
          first_run_ordinal INTEGER,
          last_run_ordinal INTEGER,
          updated_at TEXT NOT NULL,
          payload_json TEXT NOT NULL,
          driver TEXT,
          provider_instance_id TEXT
        );
        CREATE TABLE orchestration_v2_projection_provider_turns (
          provider_turn_id TEXT PRIMARY KEY,
          thread_id TEXT NOT NULL,
          provider_thread_id TEXT NOT NULL,
          node_id TEXT NOT NULL,
          run_attempt_id TEXT,
          ordinal INTEGER NOT NULL,
          status TEXT NOT NULL,
          started_at TEXT,
          completed_at TEXT,
          payload_json TEXT NOT NULL
        );
        CREATE TABLE orchestration_v2_projection_messages (
          message_id TEXT PRIMARY KEY,
          thread_id TEXT NOT NULL,
          run_id TEXT,
          node_id TEXT,
          role TEXT NOT NULL,
          streaming INTEGER NOT NULL DEFAULT 0,
          created_at TEXT NOT NULL,
          updated_at TEXT NOT NULL,
          payload_json TEXT NOT NULL
        );
        "#,
    )
    .expect("create t3 schema");
    conn
}

// ---------------------------------------------------------------------------
// 1. Package layout, pure-source & zero-copy guards
// ---------------------------------------------------------------------------

#[test]
fn antigravity_driver_and_aionui_wrapper_are_pure_source_and_decoupled() {
    let driver_dir = antigravity_driver_dir();
    let pkg = validate_conversation_adapter_package_dir(&driver_dir)
        .expect("validate antigravity embedded driver package");
    assert_eq!(pkg.manifest.runtime.protocol.as_str(), "embedded-js");
    assert_eq!(
        pkg.adapter_validation.manifest.app_kind.as_deref(),
        Some("antigravity")
    );
    let ambient = pkg
        .adapter_validation
        .manifest
        .card_kinds
        .iter()
        .find(|k| k.id == "antigravity.ambient")
        .expect("antigravity.ambient declared");
    assert!(ambient.allowed_renderers.iter().any(|r| r == "accordion"));

    // AionUI wrapper must be a standalone `kind: "wrapper"` targeting `["antigravity"]`
    let aionui_manifest_text =
        fs::read_to_string(aionui_wrapper_dir().join("conversation-adapter.json")).unwrap();
    let aionui_manifest: ConversationAdapterManifest =
        serde_json::from_str(&aionui_manifest_text).unwrap();
    assert_eq!(aionui_manifest.id, "aionui");
    assert_eq!(aionui_manifest.wraps, vec!["antigravity"]);
    assert!(ensure_not_wrapper_stream_id("aionui", Some(&aionui_manifest)).is_err());

    let mut driver_files = Vec::new();
    collect_files(&driver_dir, &mut driver_files);
    for file in &driver_files {
        let rel = file
            .strip_prefix(&driver_dir)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        assert!(
            !rel.contains("aionui"),
            "AionUI must not live inside drivers/antigravity: {rel}"
        );
        assert!(
            !rel.starts_with("cleaning/") && !rel.starts_with("wrappers/"),
            "driver must not vendor cleaning/ or wrappers/: {rel}"
        );
        if file.extension().and_then(|e| e.to_str()) == Some("mjs") {
            let content = fs::read_to_string(file).unwrap();
            for line in content.lines() {
                let t = line.trim_start();
                if t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') {
                    continue;
                }
                assert!(
                    !t.contains("hex(step_payload)"),
                    "driver must not use hex(step_payload) workaround ({rel}): {t}"
                );
                assert!(
                    !t.contains("function decodeProto("),
                    "driver must not carry handwritten JS decodeProto ({rel}): {t}"
                );
                if t.starts_with("import ") || t.starts_with("export ") || t.contains("require(") {
                    assert!(
                        !t.contains("node:"),
                        "zero node:* imports allowed ({rel}): {t}"
                    );
                    assert!(
                        !t.contains("cleaning/") && !t.contains("wrappers/"),
                        "driver must not import cleaning/ or wrappers/ ({rel}): {t}"
                    );
                }
            }
        }
    }

    let mut aionui_files = Vec::new();
    collect_files(&aionui_wrapper_dir(), &mut aionui_files);
    for file in &aionui_files {
        if file.extension().and_then(|e| e.to_str()) == Some("mjs") {
            let content = fs::read_to_string(file).unwrap();
            for line in content.lines() {
                let t = line.trim_start();
                if t.starts_with("//") || t.starts_with("/*") || t.starts_with('*') {
                    continue;
                }
                assert!(!t.contains("node:"), "zero node:* in aionui wrapper: {t}");
                assert!(
                    !t.contains("process.env"),
                    "zero process.env in aionui wrapper: {t}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Native transcript parsing, diffs, skills, plan/question, reasoning, usage
// ---------------------------------------------------------------------------

#[tokio::test]
async fn antigravity_view_file_skill_and_non_skill_and_command_normalization() {
    let dir = TempDir::new().unwrap();
    let skill_path = "/Users/test/.gemini/config/skills/sample/SKILL.md";
    let view_file_content = [
        "Created At: 2026-07-31T00:00:02Z",
        "Completed At: 2026-07-31T00:00:02Z",
        &format!("File Path: `file://{skill_path}`"),
        "Total Lines: 5",
        "1: ---",
        "2: name: sample-skill",
        "3: description: A sample skill.",
        "4: ---",
        "5: # Sample Skill",
        "The above content shows the entire, complete file contents of the requested file.",
    ]
    .join("\n");
    let t_skill = write_transcript(
        dir.path(),
        &[
            json!({
                "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
                "status": "DONE", "created_at": "2026-07-31T00:00:00Z",
                "content": "<USER_REQUEST>Read the sample skill</USER_REQUEST>"
            }),
            json!({
                "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "status": "DONE", "created_at": "2026-07-31T00:00:01Z",
                "content": "",
                "tool_calls": [{
                    "name": "view_file",
                    "args": { "toolSummary": "View sample skill", "AbsolutePath": skill_path, "IsSkillFile": true }
                }]
            }),
            json!({
                "step_index": 2, "source": "MODEL", "type": "VIEW_FILE",
                "status": "DONE", "created_at": "2026-07-31T00:00:02Z",
                "content": view_file_content
            }),
        ],
    );
    let res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": t_skill }),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(res.sessions.len(), 1);
    let parts = &res.sessions[0].turns[0].parts;
    assert_eq!(parts.len(), 2);
    assert_eq!(
        parts[0].content_card.as_ref().unwrap().kind,
        "antigravity.tool"
    );
    assert_eq!(parts[1].kind, ConversationPartKind::Metadata);
    assert_eq!(
        parts[1].content_card.as_ref().unwrap().kind,
        "antigravity.skill-content"
    );
    assert_eq!(
        parts[1].text.as_deref(),
        Some("---\nname: sample-skill\ndescription: A sample skill.\n---\n# Sample Skill")
    );

    // Non-SKILL.md VIEW_FILE remains antigravity.result
    let sub = dir.path().join("non-skill");
    let t_plain = write_transcript(
        &sub,
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-07-31T00:00:00Z", "content": "<USER_REQUEST>Read a text file</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "VIEW_FILE", "status": "DONE", "created_at": "2026-07-31T00:00:01Z", "content": "File Path: `file:///tmp/README.md`\n1: hello" }),
        ],
    );
    let plain_res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": t_plain }),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(
        plain_res.sessions[0].turns[0].parts[0]
            .content_card
            .as_ref()
            .unwrap()
            .kind,
        "antigravity.result"
    );

    // Silent successful command omits empty result and keeps execution boundary without shell_execution_projection
    let cmd_sub = dir.path().join("cmd");
    let shell_cmd = "printf '%s\\n' '--- inspect ---' && rg 'quoted && value' ./src | sed 's/;/|/' && git status --short > /tmp/status.txt";
    let t_cmd = write_transcript(
        &cmd_sub,
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-08-03T00:00:00Z", "content": "<USER_REQUEST>检查工作区</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-08-03T00:00:01Z", "tool_calls": [{ "id": "exec-1", "name": "run_command", "args": { "CommandLine": shell_cmd } }] }),
            json!({ "source": "MODEL", "type": "RUN_COMMAND", "status": "ERROR", "created_at": "2026-08-03T00:00:02Z", "content": "Error: failed" }),
        ],
    );
    let cmd_res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": t_cmd }),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    let cmd_parts = &cmd_res.sessions[0].turns[0].parts;
    assert_eq!(cmd_parts.len(), 2);
    assert_eq!(cmd_parts[0].source_execution_id.as_deref(), Some("exec-1"));
    assert_eq!(cmd_parts[1].source_execution_id.as_deref(), Some("exec-1"));
    assert_eq!(cmd_parts[0].command.as_deref(), Some(shell_cmd));
    assert!(meta_of(&cmd_parts[0])
        .get("shell_execution_projection")
        .is_none());
}

#[tokio::test]
async fn antigravity_file_diff_reconstruction_and_edit_dedup_and_repeated_write() {
    let dir = TempDir::new().unwrap();
    let target_file = "/tmp/project/repeated.py";
    let t_path = write_transcript(
        dir.path(),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-08-04T00:00:00Z", "content": "<USER_REQUEST>Create and refine</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-08-04T00:00:01Z", "tool_calls": [{ "name": "write_to_file", "args": { "CodeContent": "print(1)\n", "Overwrite": true, "TargetFile": target_file } }] }),
            json!({ "source": "MODEL", "type": "CODE_ACTION", "status": "DONE", "created_at": "2026-08-04T00:00:02Z", "content": format!("Created file file://{target_file} with requested content.") }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-08-04T00:00:03Z", "tool_calls": [{ "name": "write_to_file", "args": { "CodeContent": "print(2)\n", "Overwrite": true, "TargetFile": target_file } }] }),
            json!({ "source": "MODEL", "type": "CODE_ACTION", "status": "DONE", "created_at": "2026-08-04T00:00:04Z", "content": format!("Updated file file://{target_file} with requested content.") }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": "2026-08-04T00:00:05Z", "tool_calls": [{ "name": "edit_file", "args": { "Path": "/tmp/project/app.rs", "Target": "old_line", "Replacement": "new_line" } }] }),
            json!({ "source": "MODEL", "type": "GENERIC", "status": "DONE", "created_at": "2026-08-04T00:00:06Z", "content": "Made 1 replacement in /tmp/project/app.rs starting at line 42." }),
        ],
    );

    let res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": t_path }),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    let parts = &res.sessions[0].turns[0].parts;
    let diffs: Vec<_> = parts
        .iter()
        .filter(|p| p.kind == ConversationPartKind::FileChange)
        .collect();
    assert_eq!(diffs.len(), 3);
    assert!(diffs[0]
        .text
        .as_deref()
        .unwrap()
        .contains("new file mode 100644"));
    assert!(diffs[1]
        .text
        .as_deref()
        .unwrap()
        .contains("-print(1)\n+print(2)"));
    assert!(!diffs[1]
        .text
        .as_deref()
        .unwrap()
        .contains("new file mode 100644"));
    assert!(diffs[2]
        .text
        .as_deref()
        .unwrap()
        .contains("@@ -42,1 +42,1 @@"));
    // Redundant edit invocation cards deduplicated when concrete file_change diff exists
    assert!(
        !parts.iter().any(|p| {
            p.kind == ConversationPartKind::Tool
                && p.text
                    .as_deref()
                    .unwrap_or("")
                    .starts_with("Tool: edit_file")
        }),
        "redundant edit_file invocation part must be deduplicated"
    );
}

#[tokio::test]
async fn antigravity_sqlite_native_blob_proto_decode_and_bigint_timestamp_precision() {
    let dir = TempDir::new().unwrap();
    let sid = "33333333-3333-3333-3333-333333333333";
    let db_path = dir.path().join(format!("{sid}.db"));
    let meta_path = dir.path().join(format!("{sid}.meta"));
    fs::write(
        &meta_path,
        json!({ "cwd": "/Users/test/projects/acp-demo", "mode_id": "yolo" }).to_string(),
    )
    .unwrap();

    // Legacy user/assistant blobs with timestamp field 5 -> 1 -> { sec, nanos }
    let mut user_blob = encode_timestamp_field5(1_760_000_000, 123_600_000);
    user_blob.extend_from_slice(&from_hex("9a0111120f48656c6c6f2066726f6d2041435021"));

    // Build step_type 15 with thinking (f20.3), text (f20.1), and tool_call (f20.7)
    let mut tc = Vec::new();
    encode_len_field(1, b"call-write-1", &mut tc);
    encode_len_field(2, b"write_file", &mut tc);
    encode_len_field(
        3,
        br#"{"Path":"/tmp/demo/hello.txt","Content":"hi\n"}"#,
        &mut tc,
    );
    let mut sub20 = Vec::new();
    encode_len_field(1, b"Response from ACP assistant", &mut sub20);
    encode_len_field(3, b"Thinking deeply", &mut sub20);
    encode_len_field(7, &tc, &mut sub20);
    let mut asst_blob = encode_timestamp_field5(1_760_000_001, 499_999);
    encode_len_field(20, &sub20, &mut asst_blob);

    // step_type 132 success write_file result (status=3)
    let mut f5_sub4 = Vec::new();
    encode_len_field(1, b"call-write-1", &mut f5_sub4);
    encode_len_field(2, b"write_file", &mut f5_sub4);
    let mut f5 = Vec::new();
    encode_len_field(4, &f5_sub4, &mut f5);
    let mut f140_sub2 = Vec::new();
    encode_len_field(1, b"Created file /tmp/demo/hello.txt", &mut f140_sub2);
    let mut f140 = Vec::new();
    encode_len_field(2, &f140_sub2, &mut f140);
    let mut res_blob = Vec::new();
    encode_varint_field(4, 3, &mut res_blob);
    encode_len_field(5, &f5, &mut res_blob);
    encode_len_field(140, &f140, &mut res_blob);

    // step_type 132 error result (f31.2)
    let mut f31 = Vec::new();
    encode_len_field(2, b"permission denied", &mut f31);
    let mut err_blob = Vec::new();
    encode_varint_field(4, 2, &mut err_blob);
    encode_len_field(31, &f31, &mut err_blob);

    // Extra field with varint > Number.MAX_SAFE_INTEGER to verify host.proto.decode does not crash/corrupt
    let huge_varint: u64 = (1u64 << 54) + 12345;
    encode_varint_field(99, huge_varint, &mut user_blob);

    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps VALUES (0, 14, ?1)",
        rusqlite::params![user_blob],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps VALUES (1, 15, ?1)",
        rusqlite::params![asst_blob],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps VALUES (2, 132, ?1)",
        rusqlite::params![res_blob],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps VALUES (3, 132, ?1)",
        rusqlite::params![err_blob],
    )
    .unwrap();
    drop(conn);

    let res = run_driver(
        "read_session",
        json!({ "kind": "sqlite", "location": db_path }),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(res.sessions.len(), 1);
    let s = &res.sessions[0];
    assert_eq!(s.external_id, sid);
    assert_eq!(s.title.as_deref(), Some("Hello from ACP!"));
    assert_eq!(
        s.project_path.as_deref(),
        Some("/Users/test/projects/acp-demo")
    );
    assert_eq!(s.turns.len(), 1);
    assert_eq!(s.turns[0].prompt, "Hello from ACP!");
    // Exact millisecond timestamp rounding via BigInt:
    // 1_760_000_000 * 1000 + round(123_600_000 / 1e6) = 1_760_000_000_124ms
    assert_eq!(
        s.turns[0].started_at.as_deref(),
        Some("2025-10-09T08:53:20.124Z")
    );
    // 1_760_000_001 * 1000 + round(499_999 / 1e6) = 1_760_000_001_000ms
    assert_eq!(
        s.turns[0].ended_at.as_deref(),
        Some("2025-10-09T08:53:21.000Z")
    );

    let parts = &s.turns[0].parts;
    assert!(parts.iter().any(|p| {
        p.content_card.as_ref().map(|c| c.kind.as_str()) == Some("antigravity.reasoning")
            && p.text.as_deref() == Some("Thinking deeply")
    }));
    assert!(parts
        .iter()
        .any(|p| p.text.as_deref() == Some("Response from ACP assistant")));
    assert!(parts
        .iter()
        .any(|p| p.kind == ConversationPartKind::FileChange));
    assert!(parts.iter().any(|p| {
        p.status.as_deref() == Some("error")
            && p.text
                .as_deref()
                .unwrap_or("")
                .contains("permission denied")
    }));
}

#[tokio::test]
async fn antigravity_multibrain_discovery_ghost_filter_and_session_skipped() {
    let dir = TempDir::new().unwrap();
    let ide_id = "11111111-1111-1111-1111-111111111111";
    let cli_id = "22222222-2222-2222-2222-222222222222";
    let acp_id = "33333333-3333-3333-3333-333333333333";
    let ghost_id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb";

    write_transcript(
        &dir.path()
            .join("antigravity-ide/brain")
            .join(ide_id)
            .join(".system_generated/logs"),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-08-05T00:00:00Z", "content": "<USER_REQUEST>IDE session</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-08-05T00:00:01Z", "content": "IDE ok" }),
        ],
    );
    write_transcript(
        &dir.path()
            .join("antigravity-cli/brain")
            .join(cli_id)
            .join(".system_generated/logs"),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-08-05T00:00:00Z", "content": "<USER_REQUEST>CLI session</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-08-05T00:00:01Z", "content": "CLI ok" }),
        ],
    );

    // ACP populated db (skipped by list_sessions, reachable by targeted read_session)
    let acp_conv = dir.path().join("antigravity-acp/conversations");
    fs::create_dir_all(&acp_conv).unwrap();
    let acp_db = acp_conv.join(format!("{acp_id}.db"));
    let conn = Connection::open(&acp_db).unwrap();
    conn.execute_batch(
        "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps VALUES (0, 14, ?1)",
        rusqlite::params![from_hex("9a0111120f48656c6c6f2066726f6d2041435021")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO steps VALUES (1, 15, ?1)",
        rusqlite::params![from_hex(
            "a2011d0a1b526573706f6e73652066726f6d2041435020617373697374616e74"
        )],
    )
    .unwrap();
    drop(conn);

    // Ghost empty db
    let cli_conv = dir.path().join("antigravity-cli/conversations");
    fs::create_dir_all(&cli_conv).unwrap();
    let ghost_db = cli_conv.join(format!("{ghost_id}.db"));
    Connection::open(&ghost_db)
        .unwrap()
        .execute_batch(
            "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, step_payload BLOB);",
        )
        .unwrap();

    // Summary db with ghost + valid
    let sum_db = dir.path().join("antigravity-cli/conversation_summaries.db");
    let sconn = Connection::open(&sum_db).unwrap();
    sconn
        .execute_batch(
            "CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT, last_modified_time INTEGER, step_count INTEGER);",
        )
        .unwrap();
    sconn
        .execute(
            "INSERT INTO conversation_summaries VALUES (?1, 'Valid CLI', 1760000000000, 2)",
            [cli_id],
        )
        .unwrap();
    sconn
        .execute(
            "INSERT INTO conversation_summaries VALUES (?1, '', 1760000000000, 0)",
            [ghost_id],
        )
        .unwrap();
    drop(sconn);

    let ide_brain = dir.path().join("antigravity-ide/brain");
    let list_res = run_driver(
        "list_sessions",
        json!({ "kind": "directory", "location": ide_brain }),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    let mut ids: Vec<String> = list_res
        .session_descriptors
        .iter()
        .map(|d| d.external_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, vec![ide_id, cli_id]);

    // Targeted read resolves ACP session
    let acp_res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": ide_brain }),
        json!({ "session_id": acp_id }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(acp_res.sessions.len(), 1);
    assert_eq!(acp_res.sessions[0].external_id, acp_id);

    // Targeted read on empty db emits session_skipped (no unrelated fallback)
    let skip_res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": ide_brain }),
        json!({ "session_id": ghost_id, "source_locator": ghost_db }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert!(skip_res.sessions.is_empty());
    assert_eq!(skip_res.skipped_sessions.len(), 1);
    assert_eq!(skip_res.skipped_sessions[0].external_id, ghost_id);
    assert_eq!(skip_res.skipped_sessions[0].reason, "no_valid_steps");
}

#[tokio::test]
async fn antigravity_plan_convergence_ask_question_subagents_and_usage() {
    let dir = TempDir::new().unwrap();
    let parent_id = "aaaaaaaa-0000-4000-8000-000000000001";
    let child_id = "bbbbbbbb-0000-4000-8000-000000000002";

    let parent_dir = dir.path().join("brain").join(parent_id);
    let child_dir = dir.path().join("brain").join(child_id);
    write_transcript(
        &parent_dir.join(".system_generated/logs"),
        &[
            json!({
                "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
                "created_at": "2026-09-01T00:00:00Z",
                "content": "<USER_REQUEST>Plan, ask, delegate</USER_REQUEST>"
            }),
            json!({
                "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE",
                "created_at": "2026-09-01T00:00:01Z",
                "model": "gemini-2.5-pro", "input_tokens": 120, "output_tokens": 40,
                "tool_calls": [
                    { "id": "u1", "name": "update_steps", "args": { "steps": [{ "title": "A", "status": "pending" }, { "title": "B", "status": "pending" }] } },
                    { "id": "u2", "name": "update_steps", "args": { "steps": [{ "title": "A", "status": "done" }, { "title": "B", "status": "pending" }] } },
                    { "id": "u3", "name": "update_steps", "args": { "steps": [{ "title": "A", "status": "done" }, { "title": "B", "status": "done" }] } },
                    { "id": "q1", "name": "ask_question", "args": { "questions": [{ "question": "Proceed?", "options": ["Yes", "No"] }] } },
                    { "id": "s1", "name": "invoke_subagent", "args": { "Role": "Reviewer", "Prompt": "Audit code" } }
                ]
            }),
            json!({ "step_index": 2, "source": "MODEL", "type": "GENERIC", "call_id": "u1", "status": "DONE", "content": "ok" }),
            json!({ "step_index": 3, "source": "MODEL", "type": "GENERIC", "call_id": "u2", "status": "DONE", "content": "Steps updated." }),
            json!({ "step_index": 4, "source": "MODEL", "type": "GENERIC", "call_id": "u3", "status": "DONE", "content": "ok" }),
            json!({ "step_index": 5, "source": "MODEL", "type": "GENERIC", "call_id": "q1", "status": "DONE", "content": "A1: Yes" }),
            json!({ "step_index": 6, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "content": "Background task completed. Log ok." }),
            json!({ "step_index": 7, "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-09-01T00:00:10Z", "content": "All done." }),
        ],
    );
    let reg_dir = parent_dir.join(".system_generated/subagents");
    fs::create_dir_all(&reg_dir).unwrap();
    fs::write(
        reg_dir.join(format!("{child_id}.json")),
        json!({
            "conversationId": child_id,
            "subagentDescriptor": { "role": "Reviewer", "typeName": "research" },
            "state": "COMPLETED",
            "spawnStepIndex": 1
        })
        .to_string(),
    )
    .unwrap();
    write_transcript(
        &child_dir.join(".system_generated/logs"),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-09-01T00:00:02Z", "content": "<USER_REQUEST>Audit code</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-09-01T00:00:05Z", "content": "Audit clean." }),
        ],
    );

    let res = run_driver(
        "read_session",
        json!({ "kind": "directory", "location": dir.path() }),
        json!({ "session_id": parent_id }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(res.sessions.len(), 2);
    let parent = res
        .sessions
        .iter()
        .find(|s| s.external_id == parent_id)
        .unwrap();
    let child = res
        .sessions
        .iter()
        .find(|s| s.external_id == child_id)
        .unwrap();

    // Token usage preserved
    let usage = parent.turns[0].usage.as_ref().expect("turn usage");
    assert_eq!(usage.input_tokens, 120);
    assert_eq!(usage.output_tokens, 40);
    assert_eq!(usage.provider.as_deref(), Some("google"));

    // Plan converged from 3 update_steps to start + end only, acks hidden
    let plans: Vec<_> = parent.turns[0]
        .parts
        .iter()
        .filter(|p| p.content_card.as_ref().map(|c| c.kind.as_str()) == Some("antigravity.plan"))
        .collect();
    assert_eq!(plans.len(), 2);
    assert!(plans[0]
        .command_label
        .as_deref()
        .unwrap_or("")
        .contains("起始"));
    assert!(plans[1]
        .command_label
        .as_deref()
        .unwrap_or("")
        .contains("完成"));

    // ask_question paired answer
    let q_part = parent.turns[0]
        .parts
        .iter()
        .find(|p| p.source_execution_id.as_deref() == Some("q1"))
        .expect("ask_question part");
    assert!(q_part
        .text
        .as_deref()
        .unwrap()
        .contains("- [x] ✅ **Yes** *(已选)*"));

    // Subagent anchor + child lineage
    let anchor = parent.turns[0]
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::Subagent)
        .expect("subagent anchor");
    assert_eq!(meta_of(anchor)["child_external_id"], child_id);
    assert_eq!(child.user_visible, Some(false));
    assert_eq!(child.execution_origin.as_deref(), Some("subagent"));
    let purpose: Value = serde_json::from_str(child.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(purpose["parent_external_id"], parent_id);
    assert_eq!(purpose["parent_turn_index"], 0);
}

// ---------------------------------------------------------------------------
// 3. Standalone AionUI wrapper tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn aionui_wrapper_enriches_in_place_filters_temp_strips_team_and_degrades_on_corrupt_db() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join(".aionui/aionui-backend.db");
    let conn = create_aionui_db(&db_path);

    let normal_uuid = "11111111-aaaa-4111-8111-111111111111";
    let temp_uuid = "22222222-bbbb-4222-8222-222222222222";
    let team_uuid = "33333333-cccc-4333-8333-333333333333";
    let plain_uuid = "44444444-dddd-4444-8444-444444444444";
    let masked_uuid = "66666666-ffff-4666-8666-666666666666";

    let real_project = dir.path().join("code-space/real-project");
    let temp_workspace = dir
        .path()
        .join(".aionui/conversations/users/u1/antigravity-temp-tempconv");
    fs::create_dir_all(&real_project).unwrap();
    let real_project_s = real_project.to_string_lossy().to_string();
    let temp_ws_s = temp_workspace.to_string_lossy().to_string();

    conn.execute(
        "INSERT INTO projects VALUES ('proj-real', 'real-project', 'standard')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO projects VALUES ('proj-temp', 'antigravity-temp-tempconv', 'temp')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO folders VALUES ('fold-real', ?1)",
        [format!("file://{real_project_s}")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO folders VALUES ('fold-temp', ?1)",
        [format!("file://{temp_ws_s}")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO project_explorer VALUES ('proj-real', 'fold-real', 'workspace')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO project_explorer VALUES ('proj-temp', 'fold-temp', 'workspace')",
        [],
    )
    .unwrap();
    conn.execute("INSERT INTO teams VALUES ('team-1', ?1)", [&real_project_s])
        .unwrap();

    conn.execute(
        "INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES ('conv-norm', 'Custom AionUi Title', 'antigravity', ?1, 1000, 2000, 'proj-real', 'fold-real', 'user')",
        [json!({ "backend": "antigravity", "workspace": real_project_s }).to_string()],
    ).unwrap();
    conn.execute(
        "INSERT INTO acp_session VALUES ('conv-norm', 'builtin', 'a9f3c21e', ?1, 'idle', 2000)",
        [normal_uuid],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES ('conv-temp', 'Quick Question', 'antigravity', ?1, 1000, 3000, 'proj-temp', 'fold-temp', NULL)",
        [json!({ "backend": "antigravity", "workspace": temp_ws_s }).to_string()],
    ).unwrap();
    conn.execute(
        "INSERT INTO acp_session VALUES ('conv-temp', 'builtin', 'a9f3c21e', ?1, 'idle', 3000)",
        [temp_uuid],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES ('conv-team', 'Antigravity', 'antigravity', ?1, 1000, 4000, 'proj-real', 'fold-real', NULL)",
        [json!({ "backend": "antigravity", "teamId": "team-1", "role": "teammate", "workspace": real_project_s }).to_string()],
    ).unwrap();
    conn.execute(
        "INSERT INTO acp_session VALUES ('conv-team', 'builtin', 'a9f3c21e', ?1, 'idle', 4000)",
        [team_uuid],
    )
    .unwrap();

    // Non-antigravity extra.backend row MUST be ignored even if conv.type = 'antigravity'
    conn.execute(
        "INSERT INTO conversations (id, name, type, extra, created_at, updated_at, project_id, folder_id, name_source) VALUES ('conv-masked', 'Codex Masked Title', 'antigravity', ?1, 1000, 5000, 'proj-real', 'fold-real', 'user')",
        [json!({ "backend": "codex", "workspace": real_project_s }).to_string()],
    ).unwrap();
    conn.execute(
        "INSERT INTO acp_session VALUES ('conv-masked', 'builtin', 'codex-1', ?1, 'idle', 5000)",
        [masked_uuid],
    )
    .unwrap();
    drop(conn);

    write_cli_transcript(
        dir.path(),
        normal_uuid,
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": "<USER_REQUEST>Original raw</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "Normal reply" }),
        ],
    );
    write_cli_transcript(
        dir.path(),
        temp_uuid,
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": format!("<USER_REQUEST>hi\nActive Workspaces:\n- {temp_ws_s}</USER_REQUEST>") }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "Temp reply" }),
        ],
    );
    write_cli_transcript(
        dir.path(),
        team_uuid,
        &[
            json!({
                "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z",
                "content": "<USER_REQUEST>\n## Team Governance\n\n# You are a Team Member\nName: Antigravity\nRole: teammate\n\n## New Messages\n\n- From `team_lead` [message]: Audit the repository auth module.\n\n## Current Task Board Summary\n\nNo tasks.\n\nYou are **Antigravity** (role: teammate). Proceed with your work.\n</USER_REQUEST>"
            }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "Starting auth audit" }),
        ],
    );
    write_cli_transcript(
        dir.path(),
        plain_uuid,
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": "<USER_REQUEST>Plain CLI question</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "CLI reply" }),
        ],
    );
    write_cli_transcript(
        dir.path(),
        masked_uuid,
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": "<USER_REQUEST>Native non-aionui</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "Native reply" }),
        ],
    );

    let cli_root = dir.path().join(".gemini/antigravity-cli");
    let source = json!({
        "kind": "live",
        "location": cli_root,
        "config": { "aionui_home": dir.path().join(".aionui") }
    });
    let wrappers = vec![load_wrapper(aionui_wrapper_dir())];

    let list_res = run_wrapped(
        wrappers.clone(),
        "list_sessions",
        source.clone(),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(list_res.active_wrapper_ids, vec!["aionui"]);
    // Zero duplicates: exactly 5 descriptors
    assert_eq!(list_res.run_result.session_descriptors.len(), 5);
    let norm_desc = list_res
        .run_result
        .session_descriptors
        .iter()
        .find(|d| d.external_id == normal_uuid)
        .unwrap();
    let token_before = norm_desc.version_token.clone();

    let read_res = run_wrapped(
        wrappers.clone(),
        "read_session",
        source.clone(),
        json!({ "session_id": normal_uuid }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(read_res.attributed_sessions.len(), 1);
    let norm_s = &read_res.attributed_sessions[0];
    assert_eq!(norm_s.adapter_id, "antigravity");
    assert_eq!(
        norm_s.session.execution_origin.as_deref(),
        Some("antigravity-aionui")
    );
    assert_eq!(norm_s.session.title.as_deref(), Some("Custom AionUi Title"));
    assert_eq!(
        norm_s.session.project_path.as_deref(),
        Some(real_project_s.as_str())
    );

    let temp_s = run_wrapped(
        wrappers.clone(),
        "read_session",
        source.clone(),
        json!({ "session_id": temp_uuid }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(temp_s.attributed_sessions[0].adapter_id, "antigravity");
    assert_eq!(temp_s.attributed_sessions[0].session.project_path, None);

    let team_s = run_wrapped(
        wrappers.clone(),
        "read_session",
        source.clone(),
        json!({ "session_id": team_uuid }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(
        team_s.attributed_sessions[0]
            .session
            .execution_origin
            .as_deref(),
        Some("antigravity-aionui-team")
    );
    assert_eq!(
        team_s.attributed_sessions[0].session.turns[0].prompt,
        "- From `team_lead` [message]: Audit the repository auth module."
    );

    let masked_s = run_wrapped(
        wrappers.clone(),
        "read_session",
        source.clone(),
        json!({ "session_id": masked_uuid }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(
        masked_s.attributed_sessions[0]
            .session
            .execution_origin
            .as_deref(),
        Some("antigravity-cli")
    );

    // Rename updates version_token
    let wconn = Connection::open(&db_path).unwrap();
    wconn
        .execute(
            "UPDATE conversations SET name = 'Renamed Title', updated_at = 9999 WHERE id = 'conv-norm'",
            [],
        )
        .unwrap();
    drop(wconn);
    let list_after = run_wrapped(
        wrappers.clone(),
        "list_sessions",
        source.clone(),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    let norm_after = list_after
        .run_result
        .session_descriptors
        .iter()
        .find(|d| d.external_id == normal_uuid)
        .unwrap();
    assert_ne!(norm_after.version_token, token_before);
    let renamed_read = run_wrapped(
        wrappers.clone(),
        "read_session",
        source.clone(),
        json!({ "session_id": normal_uuid }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(
        renamed_read.attributed_sessions[0].session.title.as_deref(),
        Some("Renamed Title")
    );

    // Custom directory source must NOT probe AionUI DB
    let custom_dir = dir.path().join("custom-cli");
    write_transcript(
        &custom_dir
            .join("brain")
            .join(normal_uuid)
            .join(".system_generated/logs"),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": "<USER_REQUEST>Raw</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "Ok" }),
        ],
    );
    let custom_read = run_wrapped(
        wrappers.clone(),
        "read_session",
        json!({ "kind": "directory", "location": custom_dir, "config": { "aionui_home": dir.path().join(".aionui") } }),
        json!({ "session_id": normal_uuid }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_ne!(
        custom_read.attributed_sessions[0]
            .session
            .execution_origin
            .as_deref(),
        Some("antigravity-aionui")
    );

    // Corrupt AionUI DB degrades silently
    fs::write(&db_path, "not a sqlite file").unwrap();
    let corrupt_list = run_wrapped(
        wrappers,
        "list_sessions",
        source,
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(corrupt_list.run_result.session_descriptors.len(), 5);
}

// ---------------------------------------------------------------------------
// 4. Shared T3 Code wrapper + simultaneous AionUI + T3 Code orchestration
// ---------------------------------------------------------------------------

#[tokio::test]
async fn antigravity_with_both_aionui_and_t3code_wrappers_orders_dedups_and_attributes_cleanly() {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("t3-state");
    let t3_db = state_dir.join("statev2.sqlite");
    let conn = create_t3_db(&t3_db);

    let repo_root = dir.path().join("repos/my-repo");
    fs::create_dir_all(&repo_root).unwrap();
    let repo_s = repo_root.to_string_lossy().to_string();
    conn.execute(
        "INSERT INTO projection_projects VALUES ('proj-main', 'my-repo', ?1, '[]', '2026-11-25T01:00:00Z', '2026-11-25T05:00:00Z', NULL)",
        [&repo_s],
    ).unwrap();

    let tid = "55555555-5555-4555-8555-555555555555";
    let fork_tid = "66666666-6666-4666-8666-666666666666";
    let seg1 = "12121212-1212-4212-8212-121212121212";
    let seg2 = "34343434-3434-4434-8434-343434343434";
    let fork_native = "78787878-7878-4878-8878-787878787878";
    let sub_uuid = "99999999-9999-4999-8999-999999999999";

    conn.execute(
        "INSERT INTO orchestration_v2_projection_threads (thread_id, project_id, title, default_provider, created_at, updated_at, payload_json, provider_instance_id) VALUES (?1, 'proj-main', 'Stitched T3 Thread', 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T04:00:00Z', '{}', 'custom-inst-a')",
        [tid],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_threads (thread_id, project_id, title, default_provider, created_at, updated_at, payload_json, provider_instance_id) VALUES (?1, 'proj-main', 'User Fork Thread', 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T04:00:00Z', ?2, 'custom-inst-a')",
        rusqlite::params![
            fork_tid,
            json!({ "createdBy": "user", "creationSource": "web", "lineage": { "relationshipToParent": "fork", "parentThreadId": tid } }).to_string(),
        ],
    ).unwrap();

    // Mirror row must be filtered
    conn.execute(
        "INSERT INTO orchestration_v2_projection_threads (thread_id, project_id, title, default_provider, created_at, updated_at, payload_json, provider_instance_id) VALUES ('thread:subagent:mirror1', 'proj-main', 'Mirror', 'antigravity', '2026-11-25T01:00:00Z', '2026-11-25T04:00:00Z', ?1, 'custom-inst-a')",
        [json!({ "creationSource": "provider", "lineage": { "relationshipToParent": "subagent", "parentThreadId": tid } }).to_string()],
    ).unwrap();

    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_threads (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id) VALUES ('pt-ag', ?1, 'antigravity', '2026-11-25T04:00:00Z', '{}', 'antigravity', 'custom-inst-a')",
        [tid],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_threads (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id) VALUES ('pt-codex', ?1, 'codex', '2026-11-25T02:00:00Z', '{}', 'codex', 'codex')",
        [tid],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_threads (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id) VALUES ('pt-fork', ?1, 'antigravity', '2026-11-25T04:00:00Z', '{}', 'antigravity', 'custom-inst-a')",
        [fork_tid],
    ).unwrap();

    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_turns (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json) VALUES (?1, ?2, 'pt-ag', 'node:1', 1, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:02:00Z', ?3)",
        rusqlite::params![
            format!("provider-turn:provider:antigravity:native-turn:{seg1}:turn:1"),
            tid,
            json!({ "nativeTurnRef": { "driver": "antigravity", "nativeId": format!("{seg1}:turn:1") }, "runId": "run:1", "nodeId": "node:1" }).to_string(),
        ],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_turns (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json) VALUES ('provider-turn:provider:codex:native-turn:cx:turn:2', ?1, 'pt-codex', 'node:cx', 2, 'completed', '2026-11-25T02:00:00Z', '2026-11-25T02:01:00Z', '{}')",
        [tid],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_turns (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json) VALUES (?1, ?2, 'pt-ag', 'node:3', 3, 'completed', '2026-11-25T03:00:00Z', '2026-11-25T03:02:00Z', ?3)",
        rusqlite::params![
            format!("provider-turn:provider:antigravity:native-turn:{seg2}:turn:1"),
            tid,
            json!({ "nativeTurnRef": { "driver": "antigravity", "nativeId": format!("{seg2}:turn:1") }, "runId": "run:3", "nodeId": "node:3" }).to_string(),
        ],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_turns (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json) VALUES (?1, ?2, 'pt-fork', 'node:f1', 1, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:01:00Z', ?3)",
        rusqlite::params![
            format!("provider-turn:provider:antigravity:native-turn:{fork_native}:turn:1"),
            fork_tid,
            json!({ "nativeTurnRef": { "driver": "antigravity", "nativeId": format!("{fork_native}:turn:1") } }).to_string(),
        ],
    ).unwrap();

    // Clean prompt for turn 1 only; large unrelated body sentinel must not escape list phase
    let sentinel = "UNRELATED_T3_BODY_SENTINEL";
    conn.execute(
        "INSERT INTO orchestration_v2_projection_messages (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json) VALUES ('m1', ?1, 'run:1', 'node:1', 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?2)",
        rusqlite::params![tid, json!({ "text": "Clean DB prompt for turn 1" }).to_string()],
    ).unwrap();
    conn.execute(
        "INSERT INTO orchestration_v2_projection_messages (message_id, thread_id, role, created_at, updated_at, payload_json) VALUES ('m-other', 'other-codex', 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?1)",
        [json!({ "text": sentinel }).to_string()],
    ).unwrap();
    drop(conn);

    // Level-1 direct account dir (sha256(custom-inst-a))
    let direct_acp = state_dir
        .join("providers/antigravity")
        .join(sha256_hex("custom-inst-a"))
        .join("antigravity-acp");
    write_transcript(
        &direct_acp
            .join("brain")
            .join(seg1)
            .join(".system_generated/logs"),
        &[
            json!({ "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": "<USER_REQUEST>\n<t3_code_instructions>Mode</t3_code_instructions>\n<user_request>Wrapped turn 1</user_request>\n</USER_REQUEST>" }),
            json!({ "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:01:00Z", "input_tokens": 1000, "output_tokens": 200, "content": "Turn 1 answer", "tool_calls": [{ "name": "invoke_subagent", "args": { "Role": "Researcher", "Prompt": "Check schema" } }] }),
        ],
    );
    let sub_reg = direct_acp
        .join("brain")
        .join(seg1)
        .join(".system_generated/subagents");
    fs::create_dir_all(&sub_reg).unwrap();
    fs::write(
        sub_reg.join(format!("{sub_uuid}.json")),
        json!({ "conversationId": sub_uuid, "subagentDescriptor": { "role": "Researcher", "typeName": "research" }, "state": "COMPLETED", "spawnStepIndex": 1 }).to_string(),
    ).unwrap();
    write_transcript(
        &direct_acp
            .join("brain")
            .join(sub_uuid)
            .join(".system_generated/logs"),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:30Z", "content": "<USER_REQUEST>Check schema</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:45Z", "content": "Schema ok." }),
        ],
    );
    write_transcript(
        &direct_acp
            .join("brain")
            .join(fork_native)
            .join(".system_generated/logs"),
        &[
            json!({ "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T01:00:00Z", "content": "<USER_REQUEST>Forked question</USER_REQUEST>" }),
            json!({ "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T01:00:05Z", "content": "Forked answer" }),
        ],
    );

    // Level-2 fallback scan account dir
    let fallback_acp = state_dir.join("providers/antigravity/legacy-account-slot/antigravity-acp");
    write_transcript(
        &fallback_acp
            .join("brain")
            .join(seg2)
            .join(".system_generated/logs"),
        &[
            json!({ "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT", "created_at": "2026-11-25T03:00:00Z", "content": "<USER_REQUEST>\n<t3_code_instructions>Ignore</t3_code_instructions>\n\nFallback clean turn 2\n</USER_REQUEST>" }),
            json!({ "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE", "created_at": "2026-11-25T03:01:00Z", "input_tokens": 500, "output_tokens": 150, "content": "Turn 2 answer" }),
        ],
    );

    // Also create an AionUI DB that overlaps on `seg1` to test deterministic multi-wrapper dedup
    let aionui_db = dir.path().join(".aionui/aionui-backend.db");
    let aconn = create_aionui_db(&aionui_db);
    aconn.execute(
        "INSERT INTO conversations (id, name, type, extra, created_at, updated_at, name_source) VALUES ('conv-overlap', 'Overlap Title', 'antigravity', ?1, 1000, 2000, 'user')",
        [json!({ "backend": "antigravity" }).to_string()],
    ).unwrap();
    aconn.execute("INSERT INTO acp_session VALUES ('conv-overlap', 'builtin', 'a9f3c21e', ?1, 'idle', 2000)", [seg1]).unwrap();
    drop(aconn);

    // Pass wrappers in REVERSE order [t3code, aionui] to prove orchestrator sorts deterministically
    let wrappers = vec![
        load_wrapper(t3code_wrapper_dir()),
        load_wrapper(aionui_wrapper_dir()),
    ];
    let source = json!({
        "kind": "sqlite",
        "location": t3_db,
        "config": { "aionui_home": dir.path().join(".aionui") }
    });

    let list_res = run_wrapped(
        wrappers.clone(),
        "list_sessions",
        source.clone(),
        json!({}),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(list_res.active_wrapper_ids, vec!["aionui", "t3code"]);
    assert!(list_res.claimed_native_ids.contains(seg1));
    assert!(list_res.claimed_native_ids.contains(seg2));
    let mut list_ids: Vec<&str> = list_res
        .run_result
        .session_descriptors
        .iter()
        .map(|d| d.external_id.as_str())
        .collect();
    list_ids.sort();
    assert_eq!(
        list_ids,
        vec![format!("t3code:{tid}"), format!("t3code:{fork_tid}")]
    );
    let serialized_list = serde_json::to_string(&list_res.run_result.session_descriptors).unwrap();
    assert!(!serialized_list.contains(sentinel));

    let read_res = run_wrapped(
        wrappers.clone(),
        "read_session",
        source.clone(),
        json!({ "session_id": format!("t3code:{tid}") }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    assert_eq!(read_res.active_wrapper_ids, vec!["aionui", "t3code"]);
    assert_eq!(read_res.attributed_sessions.len(), 2);
    for attr in &read_res.attributed_sessions {
        assert_eq!(attr.adapter_id, "antigravity");
    }

    let main = &read_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == format!("t3code:{tid}"))
        .unwrap()
        .session;
    let child = &read_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == format!("t3code:{tid}:subagent:{sub_uuid}"))
        .unwrap()
        .session;

    assert_eq!(main.execution_origin.as_deref(), Some("antigravity-t3code"));
    assert_eq!(main.turns.len(), 2);
    assert_eq!(main.turns[0].prompt, "Clean DB prompt for turn 1");
    assert_eq!(main.turns[1].prompt, "Fallback clean turn 2");
    assert_eq!(main.turns[0].usage.as_ref().unwrap().input_tokens, 1000);
    assert_eq!(main.turns[1].usage.as_ref().unwrap().input_tokens, 500);
    let anchor = main.turns[0]
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::Subagent)
        .unwrap();
    assert_eq!(
        meta_of(anchor)["child_external_id"],
        format!("t3code:{tid}:subagent:{sub_uuid}")
    );
    let child_purpose: Value =
        serde_json::from_str(child.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(child_purpose["parent_external_id"], format!("t3code:{tid}"));

    // User-forked thread remains standalone with execution_purpose = null
    let fork_res = run_wrapped(
        wrappers,
        "read_session",
        source,
        json!({ "session_id": format!("t3code:{fork_tid}") }),
        vec![dir.path().to_path_buf()],
    )
    .await;
    let forked = &fork_res.attributed_sessions[0];
    assert_eq!(forked.adapter_id, "antigravity");
    assert_eq!(forked.session.execution_purpose, None);
}
