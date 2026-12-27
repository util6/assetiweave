//! End-to-end embedded QuickJS integration tests for pure-source `drivers/codex/`
//! running through the shared `cleaning/` 8-pass pipeline and unique `wrappers/t3code/`
//! ADE wrapper.
//!
//! Covers the external behavior contracts of:
//! - `scripts/codex-conversation-adapter.test.mjs`
//! - `scripts/codex-t3code-host.test.mjs`
//! - Ticket #547 (ADR-0030 Scene 2 `beforeClean` plan convergence, native zstd,
//!   UTF-16 `skill_mentions` offsets, subagent forest depth/cycle detection, T3 Code).

use conversations::{
    materialize_cleaning_runtime_scripts_at, run_embedded_js_driver, run_wrapped_embedded_js,
    ActiveWrapperPackage, ConversationAdapterManifest, ConversationPartKind,
    ConversationSourceKind, EmbeddedJsRequest, ExternalAdapterRunResult, WrappedDriverRequest,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

fn adapters_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters")
}

fn codex_driver_dir() -> PathBuf {
    adapters_root().join("drivers/codex")
}

fn load_manifest(dir: &Path) -> ConversationAdapterManifest {
    let raw = fs::read_to_string(dir.join("conversation-adapter.json")).expect("read manifest");
    serde_json::from_str(&raw).expect("parse manifest")
}

fn load_t3code_wrapper() -> ActiveWrapperPackage {
    let dir = adapters_root().join("wrappers/t3code");
    let manifest = load_manifest(&dir);
    let entry = manifest
        .runtime
        .as_ref()
        .map(|r| r.entry.clone())
        .unwrap_or_else(|| "wrapper.mjs".to_string());
    ActiveWrapperPackage {
        manifest,
        manifest_dir: dir,
        entry,
    }
}

fn msg(ts: &str, role: &str, text: &str) -> String {
    json!({
        "timestamp": ts,
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": role,
            "content": [{ "type": if role == "assistant" { "output_text" } else { "input_text" }, "text": text }],
        },
    })
    .to_string()
}

fn event_msg(ts: &str, payload: Value) -> String {
    json!({
        "timestamp": ts,
        "type": "event_msg",
        "payload": payload,
    })
    .to_string()
}

fn write_rollout(path: &Path, lines: &[String]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, lines.join("\n")).unwrap();
}

fn write_rollout_zst(path: &Path, lines: &[String]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let payload = lines.join("\n");
    let compressed = zstd::stream::encode_all(payload.as_bytes(), 3).expect("zstd encode");
    fs::write(path, compressed).unwrap();
}

fn create_codex_db(dir: &Path, sql: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let db_path = dir.join("state_5.sqlite");
    let conn = Connection::open(&db_path).expect("open state_5.sqlite");
    conn.execute_batch(sql).expect("seed state_5.sqlite");
    db_path
}

fn sql_str(path: &Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

fn part_meta(part: &conversations::NormalizedConversationPart) -> Value {
    part.metadata_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_else(|| json!({}))
}

fn card_kind_of(part: &conversations::NormalizedConversationPart) -> String {
    part.content_card
        .as_ref()
        .map(|c| c.kind.clone())
        .unwrap_or_default()
}

fn card_renderer_of(part: &conversations::NormalizedConversationPart) -> String {
    part.content_card
        .as_ref()
        .and_then(|c| c.renderer.clone())
        .unwrap_or_default()
}

fn card_role_of(part: &conversations::NormalizedConversationPart) -> String {
    part.content_card
        .as_ref()
        .and_then(|c| c.semantic_role.as_ref())
        .map(|r| {
            serde_json::to_value(r)
                .unwrap()
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .unwrap_or_default()
}

fn make_request(
    location: &Path,
    cleaning_dir: &Path,
    method: &str,
    params: Value,
    extra_roots: Vec<PathBuf>,
    config: Value,
) -> EmbeddedJsRequest {
    let dir = codex_driver_dir();
    let manifest = load_manifest(&dir);
    let mut source = json!({
        "location": location.to_string_lossy(),
    });
    if !config.is_null() {
        source["config"] = config;
    }
    let mut req = EmbeddedJsRequest::for_driver(
        dir,
        "driver.mjs".to_string(),
        method.to_string(),
        source,
        params,
        Some(manifest),
        Duration::from_secs(30),
    );
    req.cleaning_dir = Some(cleaning_dir.to_path_buf());
    req.allowed_roots.push(cleaning_dir.to_path_buf());
    req.allowed_roots.extend(extra_roots);
    req
}

async fn run_codex(location: &Path, method: &str, params: Value) -> ExternalAdapterRunResult {
    let cleaning_tmp = TempDir::new().unwrap();
    materialize_cleaning_runtime_scripts_at(cleaning_tmp.path()).unwrap();
    let req = make_request(
        location,
        cleaning_tmp.path(),
        method,
        params,
        vec![],
        json!({"include_default_roots": false}),
    );
    run_embedded_js_driver(req, None, None)
        .await
        .expect("embedded codex run")
}

async fn run_codex_with_progress(
    location: &Path,
    method: &str,
    params: Value,
) -> (ExternalAdapterRunResult, Vec<String>) {
    let cleaning_tmp = TempDir::new().unwrap();
    materialize_cleaning_runtime_scripts_at(cleaning_tmp.path()).unwrap();
    let req = make_request(
        location,
        cleaning_tmp.path(),
        method,
        params,
        vec![],
        json!({"include_default_roots": false}),
    );
    let events = Arc::new(Mutex::new(Vec::new()));
    let events_clone = Arc::clone(&events);
    let listener: conversations::ExternalAdapterProgressListener = Arc::new(move |p| {
        if let Some(op) = p.operation.as_ref() {
            events_clone.lock().unwrap().push(op.clone());
        }
    });
    let res = run_embedded_js_driver(req, None, Some(listener))
        .await
        .expect("embedded codex run with progress");
    let captured = events.lock().unwrap().clone();
    (res, captured)
}

fn create_t3_db(db_path: &Path) -> Connection {
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let conn = Connection::open(db_path).expect("create t3 sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE projection_projects (
          project_id TEXT PRIMARY KEY, title TEXT NOT NULL, workspace_root TEXT NOT NULL,
          scripts_json TEXT NOT NULL DEFAULT '[]', created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
        );
        CREATE TABLE orchestration_v2_projection_threads (
          thread_id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT NOT NULL,
          default_provider TEXT NOT NULL, runtime_mode TEXT NOT NULL DEFAULT 'full-access',
          interaction_mode TEXT NOT NULL DEFAULT 'default', active_provider_thread_id TEXT,
          created_at TEXT NOT NULL, updated_at TEXT NOT NULL, archived_at TEXT, deleted_at TEXT,
          payload_json TEXT NOT NULL, provider_instance_id TEXT, worktree_path TEXT, fork_run_ids_json TEXT
        );
        CREATE TABLE orchestration_v2_projection_provider_threads (
          provider_thread_id TEXT PRIMARY KEY, thread_id TEXT, owner_node_id TEXT, provider TEXT NOT NULL,
          provider_session_id TEXT, status TEXT NOT NULL DEFAULT 'idle', first_run_ordinal INTEGER,
          last_run_ordinal INTEGER, updated_at TEXT NOT NULL, payload_json TEXT NOT NULL,
          driver TEXT, provider_instance_id TEXT
        );
        CREATE TABLE orchestration_v2_projection_provider_turns (
          provider_turn_id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, provider_thread_id TEXT NOT NULL,
          node_id TEXT NOT NULL, run_attempt_id TEXT, ordinal INTEGER NOT NULL, status TEXT NOT NULL,
          started_at TEXT, completed_at TEXT, payload_json TEXT NOT NULL, provider_instance_id TEXT
        );
        CREATE TABLE orchestration_v2_projection_messages (
          message_id TEXT PRIMARY KEY, thread_id TEXT NOT NULL, run_id TEXT, node_id TEXT,
          role TEXT NOT NULL, streaming INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL,
          updated_at TEXT NOT NULL, payload_json TEXT NOT NULL
        );
        "#,
    )
    .expect("create t3 schema");
    conn.execute(
        "INSERT INTO projection_projects VALUES ('proj-1', 'demo-app', '/repos/demo-app', '[]', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', NULL)",
        [],
    )
    .unwrap();
    conn
}

fn insert_t3_thread(
    conn: &Connection,
    thread_id: &str,
    title: &str,
    instance_id: &str,
    deleted_at: Option<&str>,
    payload_extra: Value,
) {
    let mut payload = json!({
        "id": thread_id,
        "projectId": "proj-1",
        "title": title,
        "defaultProvider": "codex",
        "providerInstanceId": instance_id,
        "createdAt": "2026-11-25T01:00:00Z",
        "updatedAt": "2026-11-25T02:00:00Z",
        "deletedAt": deleted_at,
    });
    if let (Some(dst), Value::Object(src)) = (payload.as_object_mut(), payload_extra) {
        for (k, v) in src {
            dst.insert(k, v);
        }
    }
    conn.execute(
        "INSERT INTO orchestration_v2_projection_threads VALUES (?1, 'proj-1', ?2, 'codex', 'full-access', 'default', NULL, '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', NULL, ?3, ?4, ?5, NULL, NULL)",
        rusqlite::params![thread_id, title, deleted_at, payload.to_string(), instance_id],
    )
    .unwrap();
}

fn insert_t3_provider_thread(
    conn: &Connection,
    provider_thread_id: &str,
    thread_id: &str,
    instance_id: &str,
    native_id: &str,
) {
    let payload = json!({
        "provider": "codex",
        "driver": "codex",
        "providerInstanceId": instance_id,
        "nativeThreadRef": { "nativeId": native_id },
        "createdAt": "2026-11-25T01:00:00Z",
    });
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_threads VALUES (?1, ?2, NULL, 'codex', ?3, 'idle', 1, 1, '2026-11-25T02:00:00Z', ?4, 'codex', ?5)",
        rusqlite::params![provider_thread_id, thread_id, native_id, payload.to_string(), instance_id],
    )
    .unwrap();
}

#[allow(clippy::too_many_arguments)]
fn insert_t3_provider_turn(
    conn: &Connection,
    provider_turn_id: &str,
    thread_id: &str,
    provider_thread_id: &str,
    instance_id: &str,
    ordinal: i64,
    native_turn_id: &str,
    run_id: &str,
    started_at: &str,
    completed_at: &str,
) {
    let payload = json!({
        "nativeTurnRef": { "nativeId": native_turn_id },
        "runId": run_id,
        "nodeId": format!("node:{thread_id}:root"),
        "startedAt": started_at,
        "completedAt": completed_at,
    });
    conn.execute(
        "INSERT INTO orchestration_v2_projection_provider_turns VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'completed', ?7, ?8, ?9, ?10)",
        rusqlite::params![
            provider_turn_id,
            thread_id,
            provider_thread_id,
            format!("node:{thread_id}:root"),
            run_id,
            ordinal,
            started_at,
            completed_at,
            payload.to_string(),
            instance_id,
        ],
    )
    .unwrap();
}

fn insert_t3_message(
    conn: &Connection,
    message_id: &str,
    thread_id: &str,
    run_id: &str,
    text: &str,
    created_at: &str,
) {
    let payload = json!({
        "id": message_id,
        "role": "user",
        "text": text,
    });
    conn.execute(
        "INSERT INTO orchestration_v2_projection_messages VALUES (?1, ?2, ?3, ?4, 'user', 0, ?5, ?5, ?6)",
        rusqlite::params![message_id, thread_id, run_id, format!("node:{thread_id}:root"), created_at, payload.to_string()],
    )
    .unwrap();
}

async fn run_codex_wrapped(
    t3_dir: &Path,
    native_roots: Vec<PathBuf>,
    method: &str,
    params: Value,
    continuation_override: Option<Value>,
) -> conversations::WrappedRunResult {
    let cleaning_tmp = TempDir::new().unwrap();
    materialize_cleaning_runtime_scripts_at(cleaning_tmp.path()).unwrap();
    let dir = codex_driver_dir();
    let manifest = load_manifest(&dir);
    let mut allowed_roots = vec![t3_dir.to_path_buf(), cleaning_tmp.path().to_path_buf()];
    allowed_roots.extend(native_roots.iter().cloned());
    let req = WrappedDriverRequest {
        driver_manifest: manifest,
        driver_dir: dir,
        driver_entry: "driver.mjs".to_string(),
        wrappers: vec![load_t3code_wrapper()],
        method: method.to_string(),
        source: json!({
            "location": t3_dir.to_string_lossy(),
            "config": {
                "include_default_roots": false,
                "native_roots": native_roots.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>(),
            },
        }),
        params,
        timeout: Duration::from_secs(30),
        memory_limit_bytes: 0,
        max_stack_size_bytes: 0,
        allowed_roots,
        cleaning_dir: Some(cleaning_tmp.path().to_path_buf()),
        continuation_rules_override: continuation_override,
    };
    run_wrapped_embedded_js(req, None, None)
        .await
        .expect("wrapped codex run")
}

fn utf16_slice(text: &str, start: usize, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16(&units[start..end]).expect("valid utf-16 slice")
}

// ============================================================================
// 1. Manifest & contract checks
// ============================================================================

#[test]
fn codex_embedded_manifest_declares_pure_source_driver_without_legacy_skill_cards() {
    let dir = codex_driver_dir();
    let manifest = load_manifest(&dir);
    assert_eq!(manifest.id, "codex");
    assert_eq!(manifest.version, "2.0.0");
    assert_eq!(
        manifest.runtime.as_ref().map(|r| r.kind.clone()),
        Some(conversations::ConversationAdapterRuntimeKind::EmbeddedJs)
    );
    assert!(manifest
        .input_kinds
        .contains(&ConversationSourceKind::Sqlite));
    assert!(manifest
        .input_kinds
        .contains(&ConversationSourceKind::Directory));
    assert!(manifest.capabilities.iter().any(|c| c == "probe"));
    assert!(manifest.capabilities.iter().any(|c| c == "list_sessions"));
    assert!(manifest.capabilities.iter().any(|c| c == "read_session"));

    let card_ids: Vec<&str> = manifest.card_kinds.iter().map(|c| c.id.as_str()).collect();
    assert!(
        !card_ids.contains(&"codex.skill"),
        "legacy codex.skill card must be retired"
    );
    assert!(
        !card_ids.contains(&"codex.skill-content"),
        "legacy codex.skill-content card must be retired"
    );
    for required in [
        "codex.tool",
        "codex.command",
        "codex.result",
        "codex.file-change",
        "codex.plan",
        "codex.subagent",
        "codex.ambient",
    ] {
        assert!(card_ids.contains(&required), "missing card kind {required}");
    }

    // Zero node:* / cleaning / wrappers imports inside drivers/codex/
    let mut stack = vec![dir];
    while let Some(cur) = stack.pop() {
        for entry in fs::read_dir(cur).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|s| s.to_str()) == Some("mjs") {
                let text = fs::read_to_string(&path).unwrap();
                assert!(
                    !text.contains("\"node:") && !text.contains("'node:"),
                    "forbidden node:* import in {}",
                    path.display()
                );
                assert!(
                    !text.contains("../cleaning"),
                    "forbidden cleaning import in {}",
                    path.display()
                );
                assert!(
                    !text.contains("../wrappers"),
                    "forbidden wrappers import in {}",
                    path.display()
                );
            }
        }
    }
}

// ============================================================================
// 2. Skill XML stripping, [$slug](path) reconstruction, UTF-16 offsets
// ============================================================================

#[tokio::test]
async fn codex_embedded_skill_xml_and_link_reconstruction_preserve_utf16_offsets() {
    let tmp = TempDir::new().unwrap();
    let rollout = tmp.path().join("rollout.jsonl");
    write_rollout(
        &rollout,
        &[
            msg(
                "2026-12-26T00:00:00Z",
                "user",
                "<skill><name>my-skill</name><path>/skills/my-skill/SKILL.md</path></skill>\n请使用 [$my-skill](/skills/my-skill/SKILL.md) 完成任务",
            ),
            msg("2026-12-26T00:00:01Z", "assistant", "好的，已完成。"),
            msg(
                "2026-12-26T00:01:00Z",
                "user",
                "先提到 $foo 再链接 [$foo](/skills/foo/SKILL.md) 以及代码块：\n```\n[$ignored](/skills/ignored/SKILL.md)\n```\n行内 `[$inline](/skills/inline/SKILL.md)`",
            ),
            msg("2026-12-26T00:01:01Z", "assistant", "已处理。"),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('s-skill', '{}', 'Skill Test', '2026-12-26T00:01:01Z');",
            sql_str(&rollout)
        ),
    );

    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    assert_eq!(res.sessions.len(), 1);
    let session = &res.sessions[0];

    // No legacy codex.skill cards anywhere
    for turn in &session.turns {
        for part in &turn.parts {
            let ck = card_kind_of(part);
            assert_ne!(ck, "codex.skill");
            assert_ne!(ck, "codex.skill-content");
        }
    }

    // Turn 0: XML stripped, link reconstructed, exact UTF-16 offset
    let t0 = &session.turns[0];
    assert!(!t0.prompt.contains("<skill>"));
    assert!(t0.prompt.contains("$my-skill"));
    let m0 = t0
        .skill_mentions
        .iter()
        .find(|m| m.slug == "my-skill")
        .expect("my-skill mention");
    assert_eq!(m0.syntax_kind, "codex_link");
    assert_eq!(
        m0.explicit_path.as_deref(),
        Some("/skills/my-skill/SKILL.md")
    );
    let (s, e) = (
        m0.char_start.unwrap() as usize,
        m0.char_end.unwrap() as usize,
    );
    assert_eq!(utf16_slice(&t0.prompt, s, e), "$my-skill");

    // Turn 1: occurrence 0 is plain dollar, occurrence 1 is codex_link, code blocks ignored
    let t1 = &session.turns[1];
    assert!(t1.prompt.contains("[$ignored](/skills/ignored/SKILL.md)"));
    assert!(t1.prompt.contains("[$inline](/skills/inline/SKILL.md)"));
    let foo_mentions: Vec<_> = t1
        .skill_mentions
        .iter()
        .filter(|m| m.slug == "foo")
        .collect();
    assert_eq!(foo_mentions.len(), 2);
    assert_eq!(foo_mentions[0].syntax_kind, "dollar");
    assert_eq!(foo_mentions[0].explicit_path, None);
    assert_eq!(foo_mentions[1].syntax_kind, "codex_link");
    assert_eq!(
        foo_mentions[1].explicit_path.as_deref(),
        Some("/skills/foo/SKILL.md")
    );
    assert!(!t1
        .skill_mentions
        .iter()
        .any(|m| m.slug == "ignored" || m.slug == "inline"));
}

#[tokio::test]
async fn codex_embedded_skill_md_read_and_fenced_code_answer() {
    let tmp = TempDir::new().unwrap();
    let rollout = tmp.path().join("rollout.jsonl");
    write_rollout(
        &rollout,
        &[
            msg("2026-08-01T00:00:00Z", "user", "读一下 skill 并给示例"),
            json!({
                "timestamp": "2026-08-01T00:00:01Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call",
                    "name": "exec",
                    "call_id": "call-skill-read",
                    "input": "cat /tmp/demo/SKILL.md",
                },
            })
            .to_string(),
            json!({
                "timestamp": "2026-08-01T00:00:02Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "call-skill-read",
                    "output": "---\nname: demo-skill\ndescription: Demo\n---\n# Demo",
                },
            })
            .to_string(),
            msg(
                "2026-08-01T00:00:03Z",
                "assistant",
                "示例：\n```rust\nfn main() {}\n```",
            ),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('s1', '{}', 'Demo', '2026-08-01T00:00:03Z');",
            sql_str(&rollout)
        ),
    );
    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    let parts = &res.sessions[0].turns[0].parts;
    assert!(!parts
        .iter()
        .any(|p| card_kind_of(p) == "codex.skill" || card_kind_of(p) == "codex.skill-content"));
    let answer = parts
        .iter()
        .find(|p| card_kind_of(p) == "codex.answer")
        .expect("answer");
    assert_eq!(card_renderer_of(answer), "markdown");
    assert!(answer.text.as_deref().unwrap_or("").contains("```rust"));
}

// ============================================================================
// 3. Plan convergence via driver.beforeClean (ADR-0030 Scene 2)
// ============================================================================

#[tokio::test]
async fn codex_embedded_plan_convergence_before_clean_and_interrupted_continuation() {
    let tmp = TempDir::new().unwrap();
    let rollout = tmp.path().join("rollout.jsonl");
    let plan_call = |ts: &str, call_id: &str, explanation: &str, steps: Value| {
        json!({
            "timestamp": ts,
            "type": "response_item",
            "payload": {
                "type": "function_call",
                "name": "update_plan",
                "call_id": call_id,
                "arguments": json!({ "explanation": explanation, "plan": steps }).to_string(),
            }
        })
        .to_string()
    };
    let plan_ack = |ts: &str, call_id: &str| {
        json!({
            "timestamp": ts,
            "type": "response_item",
            "payload": { "type": "function_call_output", "call_id": call_id, "output": "Plan updated" }
        })
        .to_string()
    };

    write_rollout(
        &rollout,
        &[
            msg("2026-08-16T00:00:00Z", "user", "执行并逐步更新计划"),
            plan_call(
                "2026-08-16T00:00:01Z",
                "p1",
                "阶段一",
                json!([
                    {"step": "解析数据", "status": "in_progress"},
                    {"step": "修改引擎", "status": "pending"},
                    {"step": "验证测试", "status": "pending"}
                ]),
            ),
            plan_ack("2026-08-16T00:00:02Z", "p1"),
            plan_call(
                "2026-08-16T00:00:03Z",
                "p2",
                "阶段二",
                json!([
                    {"step": "解析数据", "status": "completed"},
                    {"step": "修改引擎", "status": "in_progress"},
                    {"step": "验证测试", "status": "pending"}
                ]),
            ),
            plan_ack("2026-08-16T00:00:04Z", "p2"),
            // Interrupted turn continuation ("继续")
            msg("2026-08-16T00:01:00Z", "user", "继续"),
            plan_call(
                "2026-08-16T00:01:01Z",
                "p3",
                "阶段三",
                json!([
                    {"step": "解析数据", "status": "completed"},
                    {"step": "修改引擎", "status": "completed"},
                    {"step": "验证测试", "status": "in_progress"}
                ]),
            ),
            plan_ack("2026-08-16T00:01:02Z", "p3"),
            plan_call(
                "2026-08-16T00:01:03Z",
                "p4",
                "全部完成",
                json!([
                    {"step": "解析数据", "status": "completed"},
                    {"step": "修改引擎", "status": "completed"},
                    {"step": "验证测试", "status": "completed"}
                ]),
            ),
            plan_ack("2026-08-16T00:01:04Z", "p4"),
            msg("2026-08-16T00:01:05Z", "assistant", "全部计划步骤已完成。"),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('s-plan', '{}', 'Plan Converge', '2026-08-16T00:01:05Z');",
            sql_str(&rollout)
        ),
    );

    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    let session = &res.sessions[0];
    // Turn continuation merged Turn 0 + Turn 1 into a single turn!
    assert_eq!(session.turns.len(), 1);
    let plan_parts: Vec<_> = session.turns[0]
        .parts
        .iter()
        .filter(|p| card_kind_of(p) == "codex.plan")
        .collect();
    assert_eq!(
        plan_parts.len(),
        2,
        "4 repeated update_plan calls must converge to initial + final"
    );
    assert_eq!(
        plan_parts[0].command_label.as_deref(),
        Some("任务 0/3 · 起始")
    );
    assert_eq!(
        plan_parts[1].command_label.as_deref(),
        Some("任务 3/3 · 完成")
    );
    assert_eq!(card_role_of(plan_parts[0]), "plan");
    assert_eq!(card_renderer_of(plan_parts[0]), "markdown");
    // Internal _plan_* metadata must be stripped
    let m0 = part_meta(plan_parts[0]);
    assert!(m0.get("_plan_step_titles").is_none());
    assert!(m0.get("_plan_done_count").is_none());
    assert!(m0.get("_plan_total_count").is_none());
    // Ack results must be pruned by cleaning Pass 04
    assert!(!session.turns[0]
        .parts
        .iter()
        .any(|p| p.text.as_deref() == Some("Plan updated")));
}

#[tokio::test]
async fn codex_embedded_plan_identical_start_end_prunes_empty_middle_turn() {
    let tmp = TempDir::new().unwrap();
    let rollout = tmp.path().join("rollout.jsonl");
    let same_plan = json!([{"step": "步骤A", "status": "in_progress"}]);
    write_rollout(
        &rollout,
        &[
            msg("2026-08-16T00:00:00Z", "user", "第一轮"),
            json!({
                "timestamp": "2026-08-16T00:00:01Z",
                "type": "response_item",
                "payload": {
                    "type": "function_call",
                    "name": "update_plan",
                    "call_id": "p1",
                    "arguments": json!({ "plan": same_plan }).to_string(),
                }
            })
            .to_string(),
            msg("2026-08-16T00:00:02Z", "assistant", "第一轮答复"),
            // Distinct non-continuation turn with ONLY a duplicate plan card
            msg("2026-08-16T00:01:00Z", "user", "检查另一个独立问题"),
            json!({
                "timestamp": "2026-08-16T00:01:01Z",
                "type": "response_item",
                "payload": {
                    "type": "function_call",
                    "name": "update_plan",
                    "call_id": "p2",
                    "arguments": json!({ "plan": same_plan }).to_string(),
                }
            })
            .to_string(),
            msg("2026-08-16T00:02:00Z", "user", "最后一轮"),
            msg("2026-08-16T00:02:01Z", "assistant", "完成"),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('s-plan-same', '{}', 'Plan Same', '2026-08-16T00:02:01Z');",
            sql_str(&rollout)
        ),
    );
    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    let session = &res.sessions[0];
    // Duplicate p2 dropped in beforeClean -> empty middle turn pruned in Pass 02!
    assert_eq!(session.turns.len(), 2);
    let all_plans: Vec<_> = session
        .turns
        .iter()
        .flat_map(|t| t.parts.iter())
        .filter(|p| card_kind_of(p) == "codex.plan")
        .collect();
    assert_eq!(all_plans.len(), 1);
}

// ============================================================================
// 4. Patch executions / multi-file diffs / nested apply_patch
// ============================================================================

#[tokio::test]
async fn codex_embedded_patch_apply_end_and_nested_apply_patch_diffs() {
    let tmp = TempDir::new().unwrap();
    let rollout = tmp.path().join("rollout.jsonl");
    write_rollout(
        &rollout,
        &[
            json!({
                "timestamp": "2026-08-09T00:00:00Z",
                "type": "session_meta",
                "payload": { "cwd": "/repo" }
            }).to_string(),
            msg("2026-08-09T00:00:01Z", "user", "修改文件"),
            json!({
                "timestamp": "2026-08-09T00:00:02Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call",
                    "name": "apply_patch",
                    "call_id": "patch-multi",
                    "input": "patch"
                }
            }).to_string(),
            json!({
                "timestamp": "2026-08-09T00:00:03Z",
                "type": "event_msg",
                "payload": {
                    "type": "patch_apply_end",
                    "call_id": "patch-multi",
                    "success": true,
                    "changes": {
                        "/repo/a.txt": { "type": "add", "content": "hello\n" },
                        "/repo/b.txt": { "type": "update", "unified_diff": "@@ -1,1 +1,1 @@\n-old\n+new" }
                    }
                }
            }).to_string(),
            json!({
                "timestamp": "2026-08-09T00:00:04Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "patch-multi",
                    "output": "Success"
                }
            }).to_string(),
            // Modern nested apply_patch without patch_apply_end (reconstructed statically)
            json!({
                "timestamp": "2026-08-09T00:00:05Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call",
                    "name": "exec",
                    "call_id": "nested-ok",
                    "input": "const p = `*** Begin Patch\n*** Add File: /repo/c.txt\n+created\n*** End Patch`;\ntools.apply_patch(p);"
                }
            }).to_string(),
            json!({
                "timestamp": "2026-08-09T00:00:06Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "nested-ok",
                    "output": "Script completed"
                }
            }).to_string(),
            // Failed modern nested apply_patch must NOT emit file_change
            json!({
                "timestamp": "2026-08-09T00:00:07Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call",
                    "name": "exec",
                    "call_id": "nested-fail",
                    "input": "tools.apply_patch(`*** Begin Patch\n*** Add File: /repo/bad.txt\n+nope\n*** End Patch`);"
                }
            }).to_string(),
            json!({
                "timestamp": "2026-08-09T00:00:08Z",
                "type": "response_item",
                "payload": {
                    "type": "custom_tool_call_output",
                    "call_id": "nested-fail",
                    "output": "apply_patch verification failed: line mismatch"
                }
            }).to_string(),
            msg("2026-08-09T00:00:09Z", "assistant", "已更新"),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('s-patch', '{}', 'Patch Test', '2026-08-09T00:00:09Z');",
            sql_str(&rollout)
        ),
    );

    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    let parts = &res.sessions[0].turns[0].parts;
    let file_changes: Vec<_> = parts
        .iter()
        .filter(|p| p.kind == ConversationPartKind::FileChange && card_renderer_of(p) == "diff")
        .collect();
    assert_eq!(
        file_changes.len(),
        3,
        "a.txt, b.txt, and c.txt should each be a diff card"
    );
    let joined: String = file_changes
        .iter()
        .filter_map(|p| p.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("diff --git a/a.txt b/a.txt"));
    assert!(joined.contains("diff --git a/b.txt b/b.txt"));
    assert!(joined.contains("diff --git a/c.txt b/c.txt"));
    assert!(!joined.contains("bad.txt"));
    assert!(parts.iter().any(|p| p
        .text
        .as_deref()
        .unwrap_or("")
        .contains("apply_patch verification failed")));
}

// ============================================================================
// 5. Execution pairing, empty result omission, controls, ambient compaction
// ============================================================================

#[tokio::test]
async fn codex_embedded_execution_pairing_controls_and_ambient_batching() {
    let tmp = TempDir::new().unwrap();
    let rollout = tmp.path().join("rollout.jsonl");
    write_rollout(
        &rollout,
        &[
            msg("2026-08-02T00:00:00Z", "user", "执行命令并检索"),
            // Interleaved command/result calls
            json!({"timestamp": "2026-08-02T00:00:01Z", "type": "response_item", "payload": {"type": "function_call", "name": "shell", "call_id": "c1", "arguments": "{\"command\":\"echo one\"}"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:02Z", "type": "response_item", "payload": {"type": "function_call", "name": "shell", "call_id": "c2", "arguments": "{\"command\":\"echo two\"}"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:03Z", "type": "response_item", "payload": {"type": "function_call_output", "call_id": "c1", "output": "{}"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:04Z", "type": "response_item", "payload": {"type": "function_call_output", "call_id": "c2", "output": "ok"}}).to_string(),
            // Low-signal wait control (dropped)
            json!({"timestamp": "2026-08-02T00:00:05Z", "type": "response_item", "payload": {"type": "function_call", "name": "wait", "call_id": "w1", "arguments": "{}"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:06Z", "type": "response_item", "payload": {"type": "function_call_output", "call_id": "w1", "output": "done"}}).to_string(),
            // Two consecutive web__run searches batched into one codex.ambient card
            json!({"timestamp": "2026-08-02T00:00:07Z", "type": "response_item", "payload": {"type": "custom_tool_call", "name": "exec", "call_id": "web1", "input": "tools.web__run({q:'rust quickjs'});"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:08Z", "type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "web1", "output": "results"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:09Z", "type": "response_item", "payload": {"type": "custom_tool_call", "name": "exec", "call_id": "web2", "input": "tools.web__run({q:'zstd'});"}}).to_string(),
            json!({"timestamp": "2026-08-02T00:00:10Z", "type": "response_item", "payload": {"type": "custom_tool_call_output", "call_id": "web2", "output": "results"}}).to_string(),
            msg("2026-08-02T00:00:11Z", "assistant", "全部执行完成。"),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('s-exec', '{}', 'Exec Test', '2026-08-02T00:00:11Z');",
            sql_str(&rollout)
        ),
    );

    let (res, ops) = run_codex_with_progress(tmp.path(), "read_session", json!({})).await;
    assert!(
        !ops.is_empty(),
        "must emit progress events during read_session"
    );
    let parts = &res.sessions[0].turns[0].parts;
    let cmd_ids: Vec<_> = parts
        .iter()
        .filter(|p| p.kind == ConversationPartKind::Command)
        .filter_map(|p| p.source_execution_id.as_deref())
        .collect();
    assert!(cmd_ids.contains(&"c1") && cmd_ids.contains(&"c2"));
    // Empty/successful command outputs omitted; wait control dropped
    assert!(!parts
        .iter()
        .any(|p| p.source_execution_id.as_deref() == Some("w1")));
    assert!(!parts
        .iter()
        .any(|p| card_kind_of(p) == "codex.result" && p.text.as_deref() == Some("{}")));
    // Consecutive web__run searches batched into one ambient card
    let ambient: Vec<_> = parts
        .iter()
        .filter(|p| card_kind_of(p) == "codex.ambient")
        .collect();
    assert_eq!(ambient.len(), 1);
    let ambient_text = ambient[0].text.as_deref().unwrap_or("");
    assert!(ambient_text.contains("rust quickjs") && ambient_text.contains("zstd"));
}

// ============================================================================
// 6. Native Rust zstd decompression & paginated rollout merging
// ============================================================================

#[tokio::test]
async fn codex_embedded_zstd_rollout_and_multipage_history_base_merge() {
    let tmp = TempDir::new().unwrap();
    let sessions_dir = tmp.path().join("sessions/2026/09/11");
    let sid = "11111111-2222-3333-4444-555555555555";
    let p1 = sessions_dir.join(format!("rollout-2026-09-11T00-00-00-{sid}_part1.jsonl.zst"));
    let p2 = sessions_dir.join(format!("rollout-2026-09-11T00-01-00-{sid}_part2.jsonl.zst"));
    write_rollout_zst(
        &p1,
        &[
            json!({"ordinal": 0, "timestamp": "2026-09-11T00:00:00Z", "type": "response_item", "payload": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": "中文提问 🚀 第一页"}]}}).to_string(),
            json!({"ordinal": 1, "timestamp": "2026-09-11T00:00:01Z", "type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "会被覆盖的旧回复"}]}}).to_string(),
        ],
    );
    write_rollout_zst(
        &p2,
        &[
            json!({"ordinal": 1, "history_base": {"end_ordinal_exclusive": 1}, "timestamp": "2026-09-11T00:01:00Z", "type": "response_item", "payload": {"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "第二页权威答复 ✨"}]}}).to_string(),
        ],
    );
    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT);
             INSERT INTO threads VALUES ('{sid}', '{}', 'Zstd Paginated', '2026-09-11T00:01:00Z');",
            sql_str(&p1)
        ),
    );

    let (listed, list_ops) = run_codex_with_progress(tmp.path(), "list_sessions", json!({})).await;
    assert!(
        !list_ops.is_empty(),
        "must emit progress events during list_sessions"
    );
    assert_eq!(listed.session_descriptors.len(), 1);
    assert_eq!(listed.session_descriptors[0].external_id, sid);

    let read = run_codex(tmp.path(), "read_session", json!({})).await;
    assert_eq!(read.sessions.len(), 1);
    let turn = &read.sessions[0].turns[0];
    assert_eq!(turn.prompt, "中文提问 🚀 第一页");
    let answers: Vec<_> = turn
        .parts
        .iter()
        .filter(|p| card_kind_of(p) == "codex.answer")
        .collect();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].text.as_deref(), Some("第二页权威答复 ✨"));
}

// ============================================================================
// 7. Subagent forest: recursion, depth limit 4, cycle detection, edges, shell
// ============================================================================

#[tokio::test]
async fn codex_embedded_subagent_forest_depth_limit_and_cycle_detection() {
    let tmp = TempDir::new().unwrap();
    let make_rollout = |name: &str, user_text: &str, assistant_text: &str| {
        let p = tmp.path().join(format!("{name}.jsonl"));
        write_rollout(
            &p,
            &[
                msg(
                    "2026-09-01T00:00:00Z",
                    "user",
                    &format!("<environment_context>env</environment_context>\n{user_text}"),
                ),
                msg("2026-09-01T00:00:01Z", "assistant", assistant_text),
            ],
        );
        p
    };
    let r_root = make_rollout("root", "主任务", "主回复");
    let r_d1 = make_rollout("d1", "一级任务", "一级结论");
    let r_d2 = make_rollout("d2", "二级任务", "二级结论");
    let r_d3 = make_rollout("d3", "三级任务", "三级结论");
    let r_d4 = make_rollout("d4", "四级任务", "四级结论");
    let r_d5 = make_rollout("d5", "五级任务", "五级结论");
    let r_cyc_a = make_rollout("cyca", "   ", "cyc A"); // whitespace-only prompt fallback
    let r_cyc_b = make_rollout("cycb", "cyc B task", "cyc B");

    let missing_shell_path = tmp.path().join("deleted-subagent.jsonl");

    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT, cwd TEXT, model TEXT, source TEXT, thread_source TEXT);
             CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);
             INSERT INTO threads VALUES ('root', '{}', 'Root', '2026-09-01T00:00:01Z', '/repo', 'gpt-5.4', NULL, 'cli');
             INSERT INTO threads VALUES ('d1', '{}', 'D1', '2026-09-01T00:00:02Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_path\":\"/root/auditor\",\"agent_nickname\":\"Auditor\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('d2', '{}', 'D2', '2026-09-01T00:00:03Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_role\":\"worker\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('d3', '{}', 'D3', '2026-09-01T00:00:04Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_role\":\"worker\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('d4', '{}', 'D4', '2026-09-01T00:00:05Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_role\":\"worker\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('d5', '{}', 'D5', '2026-09-01T00:00:06Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_role\":\"worker\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('shell-sub', '{}', 'ShellSub', '2026-09-01T00:00:07Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_role\":\"cleanup\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('cyc-a', '{}', 'CycA', '2026-09-01T00:00:08Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"parent_thread_id\":\"cyc-b\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('cyc-b', '{}', 'CycB', '2026-09-01T00:00:09Z', '/repo', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"parent_thread_id\":\"cyc-a\"}}}}}}', 'subagent');
             INSERT INTO thread_spawn_edges VALUES ('root', 'd1');
             INSERT INTO thread_spawn_edges VALUES ('d1', 'd2');
             INSERT INTO thread_spawn_edges VALUES ('d2', 'd3');
             INSERT INTO thread_spawn_edges VALUES ('d3', 'd4');
             INSERT INTO thread_spawn_edges VALUES ('d4', 'd5');
             INSERT INTO thread_spawn_edges VALUES ('root', 'shell-sub');",
            sql_str(&r_root),
            sql_str(&r_d1),
            sql_str(&r_d2),
            sql_str(&r_d3),
            sql_str(&r_d4),
            sql_str(&r_d5),
            sql_str(&missing_shell_path),
            sql_str(&r_cyc_a),
            sql_str(&r_cyc_b),
        ),
    );

    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    // Warnings emitted for depth limit > 4 and cycle
    assert!(
        res.warnings.iter().any(|w| w.contains("depth limit")),
        "expected depth limit warning, got: {:?}",
        res.warnings
    );
    assert!(
        res.warnings.iter().any(|w| w.contains("cycle")),
        "expected cycle warning, got: {:?}",
        res.warnings
    );

    let root = res
        .sessions
        .iter()
        .find(|s| s.external_id == "root")
        .expect("root");
    assert_eq!(root.user_visible, Some(true));
    assert!(root.turns[0]
        .parts
        .iter()
        .any(|p| p.kind == ConversationPartKind::Subagent));

    let d1 = res
        .sessions
        .iter()
        .find(|s| s.external_id == "d1")
        .expect("d1");
    assert_eq!(d1.user_visible, Some(false));
    assert_eq!(d1.turns[0].prompt, "一级任务");
    let d1_purpose: Value = serde_json::from_str(d1.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(d1_purpose["parent_external_id"], "root");
    assert_eq!(d1_purpose["parent_turn_index"], 0);
    assert_eq!(d1_purpose["agent_role"], "auditor");

    // Shell subagent preserved when rollout was deleted
    let shell_sub = res
        .sessions
        .iter()
        .find(|s| s.external_id == "shell-sub")
        .expect("shell-sub");
    assert_eq!(shell_sub.user_visible, Some(false));
    assert!(shell_sub.turns[0].parts[0]
        .text
        .as_deref()
        .unwrap_or("")
        .contains("已清理"));

    // Orphan whitespace-only subagent falls back to placeholder prompt
    let cyca = res
        .sessions
        .iter()
        .find(|s| s.external_id == "cyc-a")
        .expect("cyc-a");
    assert_eq!(cyca.turns[0].prompt, "Subagent execution");
}

// ============================================================================
// 8. Internal execution paths, large title safety, token usage, protocol frames
// ============================================================================

#[tokio::test]
async fn codex_embedded_internal_paths_large_title_usage_and_protocol_frames() {
    let tmp = TempDir::new().unwrap();
    let r_good = tmp.path().join("good.jsonl");
    let r_probe = tmp.path().join("probe.jsonl");
    let huge_prompt = format!("超长标题 {} 结尾", "A".repeat(200_000));
    write_rollout(
        &r_good,
        &[
            json!({"timestamp": "2026-12-25T00:00:00Z", "type": "session_meta", "payload": {"model": "gpt-5.4", "model_provider": "openai", "cwd": "/Users/dev/project"}}).to_string(),
            json!({"timestamp": "2026-12-25T00:00:00.5Z", "type": "response_item", "payload": {"type": "message", "role": "developer", "content": [{"type": "input_text", "text": "<system-reminder>lead</system-reminder>"}]}}).to_string(),
            event_msg("2026-12-25T00:00:01Z", json!({"type": "user_message", "message": huge_prompt})),
            // Duplicate response_item echo must be deduplicated
            msg("2026-12-25T00:00:01.1Z", "user", &huge_prompt),
            event_msg("2026-12-25T00:00:02Z", json!({"type": "token_count", "info": {"last_token_usage": {"input_tokens": 100, "cached_input_tokens": 20, "output_tokens": 30, "reasoning_output_tokens": 10}}})),
            event_msg("2026-12-25T00:00:02.5Z", json!({"type": "token_count", "info": {"last_token_usage": {"input_tokens": 50, "output_tokens": 15}}})),
            msg("2026-12-25T00:00:03Z", "assistant", "第一轮完成"),
            event_msg("2026-12-25T00:00:03.5Z", json!({"type": "task_complete"})),
            // Turn without token_count must omit usage
            msg("2026-12-26T00:00:00Z", "user", "<environment_context>ctx</environment_context>\n第二天提问"),
            msg("2026-12-26T00:00:01Z", "assistant", "第二天答复"),
        ],
    );
    write_rollout(
        &r_probe,
        &[msg("2026-12-25T00:00:00Z", "user", "probe run")],
    );

    create_codex_db(
        tmp.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT, cwd TEXT);
             INSERT INTO threads VALUES ('good', '{}', '', '2026-12-26T00:00:01Z', '/Users/dev/project');
             INSERT INTO threads VALUES ('probe-1', '{}', 'Probe', '2026-12-25T00:00:00Z', '/tmp/execution-scratch/run-1');
             INSERT INTO threads VALUES ('probe-2', '{}', 'Probe2', '2026-12-25T00:00:00Z', '/tmp/cache/probe/child');",
            sql_str(&r_good),
            sql_str(&r_probe),
            sql_str(&r_probe),
        ),
    );

    let listed = run_codex(tmp.path(), "list_sessions", json!({})).await;
    assert_eq!(listed.session_descriptors.len(), 1);
    assert_eq!(listed.session_descriptors[0].external_id, "good");

    let res = run_codex(tmp.path(), "read_session", json!({})).await;
    assert_eq!(res.sessions.len(), 1);
    let session = &res.sessions[0];
    assert!(
        session.title.as_deref().unwrap_or("").chars().count() <= 36,
        "large title must be bounded"
    );
    assert_eq!(
        session.turns.len(),
        2,
        "response_item echo must be deduplicated"
    );
    // Leading developer frame attached to Turn 0
    assert!(session.turns[0]
        .parts
        .iter()
        .any(|p| card_kind_of(p) == "codex.ambient"));
    // Accumulated usage on Turn 0, None on Turn 1
    let u0 = session.turns[0].usage.as_ref().expect("turn 0 usage");
    assert_eq!(u0.input_tokens, 150);
    assert_eq!(u0.cache_read_tokens, 20);
    assert_eq!(u0.output_tokens, 45);
    assert_eq!(u0.reasoning_tokens, 10);
    assert!(session.turns[1].usage.is_none());
    // Environment envelope stripped into prompt_envelope on Turn 1
    assert!(!session.turns[1].prompt.contains("<environment_context>"));
    assert!(session.turns[1]
        .parts
        .iter()
        .any(|p| card_kind_of(p) == "prompt_envelope"));
}

// ============================================================================
// 9. T3 Code shared wrapper integration
// ============================================================================

#[tokio::test]
async fn codex_t3code_wrapper_claims_stitches_dedupes_shadow_and_recomputes_skill_offsets() {
    let t3_dir = TempDir::new().unwrap();
    let home_a = TempDir::new().unwrap();
    let home_b = TempDir::new().unwrap();
    let shadow_link = t3_dir.path().join("shadow-home-a");
    #[cfg(unix)]
    std::os::unix::fs::symlink(home_a.path(), &shadow_link).unwrap();

    // Native home A: claimed session + its child subagent + imported base + unowned native session
    let r_seg1 = home_a.path().join("seg1.jsonl");
    let r_child = home_a.path().join("child1.jsonl");
    let r_import = home_a.path().join("import1.jsonl");
    let r_unowned = home_a.path().join("unowned.jsonl");
    write_rollout(
        &r_seg1,
        &[
            msg("2026-11-25T01:00:00Z", "user", "raw prompt seg1"),
            msg("2026-11-25T01:00:05Z", "assistant", "answer seg1"),
        ],
    );
    write_rollout(
        &r_child,
        &[
            msg("2026-11-25T01:00:02Z", "user", "subtask for t3"),
            msg("2026-11-25T01:00:03Z", "assistant", "subtask done"),
        ],
    );
    write_rollout(
        &r_import,
        &[
            msg("2026-11-25T00:10:00Z", "user", "imported native prompt"),
            msg(
                "2026-11-25T00:10:05Z",
                "assistant",
                "imported native answer",
            ),
        ],
    );
    write_rollout(
        &r_unowned,
        &[
            msg("2026-11-25T00:00:00Z", "user", "native only prompt"),
            msg("2026-11-25T00:00:05Z", "assistant", "native only answer"),
        ],
    );
    create_codex_db(
        home_a.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT, cwd TEXT, model TEXT, source TEXT, thread_source TEXT);
             CREATE TABLE thread_spawn_edges (parent_thread_id TEXT, child_thread_id TEXT);
             INSERT INTO threads VALUES ('native-seg1', '{}', 'Seg1', '2026-11-25T01:00:05Z', '/repos/demo-app', 'gpt-5.4', NULL, 'cli');
             INSERT INTO threads VALUES ('native-child1', '{}', 'Child1', '2026-11-25T01:00:03Z', '/repos/demo-app', 'gpt-5.4', '{{\"subagent\":{{\"thread_spawn\":{{\"agent_role\":\"scout\"}}}}}}', 'subagent');
             INSERT INTO threads VALUES ('native-import', '{}', 'Import', '2026-11-25T00:10:05Z', '/repos/demo-app', 'gpt-5.4', NULL, 'cli');
             INSERT INTO threads VALUES ('native-unowned', '{}', 'Unowned', '2026-11-25T00:00:05Z', '/repos/demo-app', 'gpt-5.4', NULL, 'cli');
             INSERT INTO thread_spawn_edges VALUES ('native-seg1', 'native-child1');",
            sql_str(&r_seg1),
            sql_str(&r_child),
            sql_str(&r_import),
            sql_str(&r_unowned),
        ),
    );

    // Native home B: stitched second account segment
    let r_seg2 = home_b.path().join("seg2.jsonl");
    write_rollout(
        &r_seg2,
        &[
            msg("2026-11-25T01:01:00Z", "user", "raw prompt seg2"),
            msg("2026-11-25T01:01:05Z", "assistant", "answer seg2"),
        ],
    );
    create_codex_db(
        home_b.path(),
        &format!(
            "CREATE TABLE threads (id TEXT, rollout_path TEXT, title TEXT, updated_at TEXT, cwd TEXT, model TEXT, source TEXT, thread_source TEXT);
             INSERT INTO threads VALUES ('native-seg2', '{}', 'Seg2', '2026-11-25T01:01:05Z', '/repos/demo-app', 'gpt-5.4', NULL, 'cli');",
            sql_str(&r_seg2),
        ),
    );

    // T3 settings.json referencing homeA, shadow symlink, and homeB
    fs::write(
        t3_dir.path().join("settings.json"),
        json!({
            "providerInstances": {
                "inst-a": {
                    "driver": "codex",
                    "enabled": true,
                    "config": {
                        "homePath": home_a.path().to_string_lossy(),
                        "shadowHomePath": shadow_link.to_string_lossy(),
                    }
                },
                "inst-b": {
                    "driver": "codex",
                    "enabled": true,
                    "config": {
                        "homePath": home_b.path().to_string_lossy(),
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    let t3_db = t3_dir.path().join("statev2.sqlite");
    let conn = create_t3_db(&t3_db);
    // 1. Active stitched thread with clean prompt containing $deploy-ops (offset shifts after unwrap/align!)
    insert_t3_thread(
        &conn,
        "t3-main",
        "Stitched Codex",
        "inst-a",
        None,
        json!({}),
    );
    insert_t3_provider_thread(&conn, "pt-a", "t3-main", "inst-a", "native-seg1");
    insert_t3_provider_thread(&conn, "pt-b", "t3-main", "inst-b", "native-seg2");
    insert_t3_provider_turn(
        &conn,
        "turn-1",
        "t3-main",
        "pt-a",
        "inst-a",
        1,
        "native-seg1:turn:1",
        "run:thread:t3-main:ordinal:1",
        "2026-11-25T01:00:00Z",
        "2026-11-25T01:00:05Z",
    );
    insert_t3_provider_turn(
        &conn,
        "turn-2",
        "t3-main",
        "pt-b",
        "inst-b",
        2,
        "native-seg2:turn:1",
        "run:thread:t3-main:ordinal:2",
        "2026-11-25T01:01:00Z",
        "2026-11-25T01:01:05Z",
    );
    insert_t3_message(
        &conn,
        "m1",
        "t3-main",
        "run:thread:t3-main:ordinal:1",
        "干净标题请用 $deploy-ops 部署",
        "2026-11-25T01:00:00Z",
    );
    insert_t3_message(
        &conn,
        "m2",
        "t3-main",
        "run:thread:t3-main:ordinal:2",
        "第二段干净提问",
        "2026-11-25T01:01:00Z",
    );

    // 2. Imported thread (`import:<provider>:<nativeId>`) preserves native history
    insert_t3_thread(
        &conn,
        "import:codex:native-import",
        "Imported Thread",
        "inst-a",
        None,
        json!({
            "importBase": { "nativeThreadRef": { "nativeId": "native-import" } }
        }),
    );
    insert_t3_provider_thread(
        &conn,
        "pt-imp",
        "import:codex:native-import",
        "inst-a",
        "native-import",
    );
    insert_t3_provider_turn(
        &conn,
        "turn-imp",
        "import:codex:native-import",
        "pt-imp",
        "inst-a",
        1,
        "native-import:turn:1",
        "run:thread:import:ordinal:1",
        "2026-11-25T00:10:00Z",
        "2026-11-25T00:10:05Z",
    );

    let mut native_roots = vec![home_a.path().to_path_buf(), home_b.path().to_path_buf()];
    #[cfg(unix)]
    native_roots.push(shadow_link.clone());

    let wrapped = run_codex_wrapped(
        t3_dir.path(),
        native_roots.clone(),
        "read_session",
        json!({}),
        None,
    )
    .await;
    assert_eq!(wrapped.target_driver_id, "codex");
    assert!(wrapped.claimed_native_ids.contains("native-seg1"));
    assert!(wrapped.claimed_native_ids.contains("native-seg2"));
    assert!(
        !wrapped.claimed_native_ids.contains("native-import"),
        "imported base must remain native"
    );
    assert!(!wrapped.claimed_native_ids.contains("native-unowned"));

    // All sessions strictly attributed to "codex", never "t3code"
    for item in &wrapped.attributed_sessions {
        assert_eq!(item.adapter_id, "codex");
    }

    // Stitched T3 session exists with 2 turns, aligned clean prompts, and accurate UTF-16 skill offset!
    let t3_main = wrapped
        .run_result
        .sessions
        .iter()
        .find(|s| s.external_id == "t3code:t3-main")
        .expect("t3code:t3-main");
    assert_eq!(t3_main.turns.len(), 2);
    assert_eq!(t3_main.turns[0].prompt, "干净标题请用 $deploy-ops 部署");
    assert_eq!(t3_main.turns[1].prompt, "第二段干净提问");
    let mention = t3_main.turns[0]
        .skill_mentions
        .iter()
        .find(|m| m.slug == "deploy-ops")
        .expect("deploy-ops mention after prompt align");
    let (s, e) = (
        mention.char_start.unwrap() as usize,
        mention.char_end.unwrap() as usize,
    );
    assert_eq!(utf16_slice(&t3_main.turns[0].prompt, s, e), "$deploy-ops");

    // Child subagent remapped under t3code:t3-main:subagent:native-child1 and NOT duplicated natively
    let t3_child = wrapped
        .run_result
        .sessions
        .iter()
        .find(|s| s.external_id == "t3code:t3-main:subagent:native-child1")
        .expect("remapped t3 child");
    assert_eq!(t3_child.user_visible, Some(false));
    let child_purpose: Value =
        serde_json::from_str(t3_child.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(child_purpose["parent_external_id"], "t3code:t3-main");
    assert!(
        !wrapped
            .run_result
            .sessions
            .iter()
            .any(|s| s.external_id == "native-child1"),
        "claimed root's subagent must not leak natively"
    );

    // Continuation policy override changes source_fingerprint deterministically
    let wrapped_override = run_codex_wrapped(
        t3_dir.path(),
        native_roots,
        "read_session",
        json!({}),
        Some(json!({ "exact_phrases": ["继续执行自定义口令"] })),
    )
    .await;
    let t3_main_override = wrapped_override
        .run_result
        .sessions
        .iter()
        .find(|s| s.external_id == "t3code:t3-main")
        .expect("t3code:t3-main override");
    assert_ne!(
        t3_main.source_fingerprint,
        t3_main_override.source_fingerprint
    );
}
