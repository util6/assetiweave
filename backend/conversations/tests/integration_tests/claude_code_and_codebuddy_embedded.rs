//! End-to-end embedded QuickJS integration tests for pure-source `drivers/claude-code/`
//! and `drivers/codebuddy/` running through the shared `cleaning/` 8-pass pipeline and
//! unique `wrappers/t3code/` ADE wrapper.
//!
//! Covers the external behavior contracts of:
//! - `scripts/claude-code-conversation-adapter.test.mjs`
//! - `scripts/claude-code-t3code-host.test.mjs`
//! - `scripts/codebuddy-conversation-adapter.test.mjs`
//! - `scripts/codebuddy-t3code-host.test.mjs`

use conversations::{
    materialize_cleaning_runtime_scripts_at, run_embedded_js_driver, run_wrapped_embedded_js,
    ActiveWrapperPackage, ConversationAdapterManifest, ConversationPartKind, EmbeddedJsRequest,
    WrappedDriverRequest,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

fn adapters_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters")
}

fn driver_dir(id: &str) -> PathBuf {
    adapters_root().join("drivers").join(id)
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

fn msg(ts: &str, role: &str, content: Value, extra: Option<Value>) -> String {
    let mut obj = json!({
        "timestamp": ts,
        "type": role,
        "message": { "role": role, "content": content },
    });
    if let (Some(dst), Some(Value::Object(src))) = (obj.as_object_mut(), extra) {
        for (k, v) in src {
            dst.insert(k, v);
        }
    }
    obj.to_string()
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
    default_provider: &str,
    instance_id: &str,
    deleted_at: Option<&str>,
    payload_extra: Value,
) {
    let mut payload = json!({
        "id": thread_id,
        "title": title,
        "deletedAt": deleted_at,
        "providerInstanceId": instance_id,
        "worktreePath": "/repos/demo-app"
    });
    if let (Some(dst), Some(src)) = (payload.as_object_mut(), payload_extra.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_threads
           (thread_id, project_id, title, default_provider, created_at, updated_at, deleted_at, payload_json, provider_instance_id, worktree_path)
           VALUES (?1, 'proj-1', ?2, ?3, '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?4, ?5, ?6, '/repos/demo-app')"#,
        rusqlite::params![thread_id, title, default_provider, deleted_at, payload.to_string(), instance_id],
    )
    .unwrap();
}

fn insert_t3_binding(
    conn: &Connection,
    provider: &str,
    instance_id: &str,
    thread_id: &str,
    native_id: &str,
    ordinal: i64,
    started_at: &str,
) {
    let pt_id = format!(
        "provider-thread:provider:{provider}:provider-instance:{instance_id}:native-thread:{native_id}"
    );
    let pt_payload = json!({
        "id": pt_id,
        "driver": provider,
        "providerInstanceId": instance_id,
        "nativeThreadRef": { "driver": provider, "nativeId": native_id }
    });
    conn.execute(
        r#"INSERT OR IGNORE INTO orchestration_v2_projection_provider_threads
           (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
           VALUES (?1, ?2, ?3, '2026-11-25T02:00:00Z', ?4, ?3, ?5)"#,
        rusqlite::params![pt_id, thread_id, provider, pt_payload.to_string(), instance_id],
    )
    .unwrap();
    let run_id = format!("run:thread:{thread_id}:ordinal:{ordinal}");
    let node_id = format!("node:run:run%3Athread%3A{thread_id}%3Aordinal%3A{ordinal}:root");
    let turn_id = format!(
        "provider-turn:provider:{provider}:provider-instance:{instance_id}:native-turn:{native_id}:turn:{ordinal}"
    );
    let turn_payload = json!({
        "nativeTurnRef": { "driver": provider, "nativeId": format!("{native_id}:turn:{ordinal}") },
        "runId": run_id,
        "nodeId": node_id
    });
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_provider_turns
           (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json, provider_instance_id)
           VALUES (?1, ?2, ?3, ?4, ?5, 'completed', ?6, ?6, ?7, ?8)"#,
        rusqlite::params![turn_id, thread_id, pt_id, node_id, ordinal, started_at, turn_payload.to_string(), instance_id],
    )
    .unwrap();
}

fn insert_t3_user_msg(conn: &Connection, thread_id: &str, ordinal: i64, text: &str) {
    let payload = json!({ "text": text, "createdBy": "user", "creationSource": "web" });
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_messages
           (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
           VALUES (?1, ?2, ?3, ?4, 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?5)"#,
        rusqlite::params![
            format!("{thread_id}-msg-{ordinal}"),
            thread_id,
            format!("run:thread:{thread_id}:ordinal:{ordinal}"),
            format!("node:run:run%3Athread%3A{thread_id}%3Aordinal%3A{ordinal}:root"),
            payload.to_string(),
        ],
    )
    .unwrap();
}

async fn run_driver(
    id: &str,
    cleaning_dir: &Path,
    allowed_roots: Vec<PathBuf>,
    method: &str,
    source: Value,
    params: Value,
) -> conversations::ExternalAdapterRunResult {
    let dir = driver_dir(id);
    let manifest = load_manifest(&dir);
    let mut req = EmbeddedJsRequest::for_driver(
        dir,
        "driver.mjs".to_string(),
        method.to_string(),
        source,
        params,
        Some(manifest),
        Duration::from_secs(20),
    );
    req.cleaning_dir = Some(cleaning_dir.to_path_buf());
    for root in allowed_roots {
        if !req.allowed_roots.contains(&root) {
            req.allowed_roots.push(root);
        }
    }
    run_embedded_js_driver(req, None, None)
        .await
        .unwrap_or_else(|e| panic!("{id} {method} failed: {e}"))
}

fn meta_of(part: &conversations::NormalizedConversationPart) -> Value {
    part.metadata_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_else(|| json!({}))
}

#[tokio::test]
async fn claude_code_embedded_read_edit_bash_usage_and_internal_filter() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let fixtures = temp.path().join("projects");
    fs::create_dir_all(&fixtures).unwrap();

    // 1. Read in-place ambient normalization + successful body removed
    fs::write(
        fixtures.join("session-read.jsonl"),
        [
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "读取入口文件" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:01Z",
                "assistant",
                json!([{
                    "type": "tool_use",
                    "id": "tool-read",
                    "name": "Read",
                    "input": { "file_path": "/tmp/project/src/main.ts", "offset": 10, "limit": 20 }
                }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:02Z",
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "tool-read", "content": "10->const value = true;" }]),
                Some(json!({ "toolUseResult": { "type": "text", "file": { "filePath": "/tmp/project/src/main.ts" } } })),
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    // 2. Edit canonical structuredPatch diff
    fs::write(
        fixtures.join("session-edit.jsonl"),
        [
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "修改入口文件" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:01Z",
                "assistant",
                json!([{
                    "type": "tool_use",
                    "id": "tool-edit",
                    "name": "Edit",
                    "input": { "file_path": "/tmp/project/src/main.ts", "old_string": "old", "new_string": "new" }
                }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:02Z",
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "tool-edit", "content": "updated successfully" }]),
                Some(json!({
                    "toolUseResult": {
                        "filePath": "/tmp/project/src/main.ts",
                        "structuredPatch": [{
                            "oldStart": 4, "oldLines": 1, "newStart": 4, "newLines": 1,
                            "lines": ["-old", "+new"]
                        }]
                    }
                })),
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    // 3. Failed Bash stays raw + multi-step usage + fallback model + zero-token turn omitted
    let bash_cmd = "printf '%s\\n' '--- inspect ---' && rg 'quoted && value' ./src | sed 's/;/|/' && git status --short > /tmp/status.txt";
    fs::write(
        fixtures.join("session-bash-usage.jsonl"),
        [
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "检查工作区" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:01Z",
                "assistant",
                json!([{
                    "type": "tool_use",
                    "id": "tool-shell",
                    "name": "Bash",
                    "input": { "command": bash_cmd, "description": "inspect" }
                }]),
                Some(json!({ "usage": { "input_tokens": 120, "output_tokens": 30, "cache_read_input_tokens": 50 } })),
            ),
            msg(
                "2026-08-05T00:00:02Z",
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "tool-shell", "content": "Error: failed", "is_error": true }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:03Z",
                "assistant",
                json!([{ "type": "text", "text": "检查失败" }]),
                Some(json!({ "usage": { "input_tokens": 20, "output_tokens": 10, "reasoning_tokens": 5 } })),
            ),
            msg(
                "2026-08-05T00:01:00Z",
                "user",
                json!([{ "type": "text", "text": "无用量轮次" }]),
                None,
            ),
            msg(
                "2026-08-05T00:01:01Z",
                "assistant",
                json!([{ "type": "text", "text": "ok" }]),
                None,
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    // 4. Internal execution path must be filtered out
    fs::write(
        fixtures.join("session-probe.jsonl"),
        [
            json!({
                "timestamp": "2026-08-05T00:00:00Z",
                "type": "user",
                "cwd": "/tmp/assetiweave-probe/run-1",
                "message": { "role": "user", "content": [{ "type": "text", "text": "probe" }] }
            })
            .to_string(),
            msg(
                "2026-08-05T00:00:01Z",
                "assistant",
                json!([{ "type": "text", "text": "probe reply" }]),
                None,
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    let read_res = run_driver(
        "claude-code",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-read" }),
    )
    .await;
    let read_parts = &read_res.sessions[0].turns[0].parts;
    assert_eq!(read_parts.len(), 1);
    assert_eq!(
        read_parts[0].source_execution_id.as_deref(),
        Some("tool-read")
    );
    assert_eq!(
        read_parts[0].content_card.as_ref().unwrap().kind,
        "claude-code.ambient"
    );
    assert_eq!(
        read_parts[0]
            .content_card
            .as_ref()
            .unwrap()
            .renderer
            .as_deref(),
        Some("compact_action")
    );
    assert_eq!(
        read_parts[0].text.as_deref(),
        Some("Read /tmp/project/src/main.ts#L10-29")
    );

    let edit_res = run_driver(
        "claude-code",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-edit" }),
    )
    .await;
    let edit_parts = &edit_res.sessions[0].turns[0].parts;
    assert_eq!(edit_parts.len(), 2);
    assert_eq!(edit_parts[1].kind, ConversationPartKind::FileChange);
    assert_eq!(
        edit_parts[1].content_card.as_ref().unwrap().kind,
        "claude-code.file-change"
    );
    assert_eq!(
        edit_parts[1]
            .content_card
            .as_ref()
            .unwrap()
            .renderer
            .as_deref(),
        Some("diff")
    );
    let diff = edit_parts[1].text.as_deref().unwrap();
    assert!(diff.contains("diff --git a/tmp/project/src/main.ts b/tmp/project/src/main.ts"));
    assert!(diff.contains("@@ -4,1 +4,1 @@\n-old\n+new"));
    assert!(!diff.contains("updated successfully"));

    let bash_res = run_driver(
        "claude-code",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-bash-usage" }),
    )
    .await;
    let bash_session = &bash_res.sessions[0];
    assert_eq!(bash_session.turns.len(), 2);
    assert_eq!(
        bash_session.turns[0].parts[0].command.as_deref(),
        Some(bash_cmd)
    );
    assert_eq!(
        bash_session.turns[0].parts[1].text.as_deref(),
        Some("Error: failed")
    );
    assert!(meta_of(&bash_session.turns[0].parts[0])
        .get("shell_execution_projection")
        .is_none());
    let u0 = bash_session.turns[0].usage.as_ref().expect("turn 0 usage");
    assert_eq!(u0.input_tokens, 140);
    assert_eq!(u0.output_tokens, 40);
    assert_eq!(u0.cache_read_tokens, 50);
    assert_eq!(u0.reasoning_tokens, 5);
    assert_eq!(
        bash_session.turns[0].model.as_deref(),
        Some("claude-3-7-sonnet-20250219")
    );
    assert!(bash_session.turns[1].usage.is_none());
    assert!(bash_session.turns[1].model.is_none());

    let probe_res = run_driver(
        "claude-code",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-probe" }),
    )
    .await;
    assert!(probe_res.sessions.is_empty());
}

#[tokio::test]
async fn claude_code_embedded_wire_routing_notifications_and_subagents() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let fixtures = temp.path().join("projects");
    let sub_dir = fixtures.join("session-parent/subagents");
    fs::create_dir_all(&sub_dir).unwrap();

    // Parent session: local command drops, leading context, isMeta, task-notification backfill (incl isSynthetic),
    // interrupt absorption, disk subagent, and inline sidechain subagent.
    fs::write(
        fixtures.join("session-parent.jsonl"),
        [
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "/provider" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "<command-name>/exit</command-name><local-command-stdout>bye</local-command-stdout>" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "<system-reminder>leading context</system-reminder>" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:00Z",
                "user",
                json!([{ "type": "text", "text": "leading meta note" }]),
                Some(json!({ "isMeta": true })),
            ),
            msg(
                "2026-08-05T00:00:01Z",
                "user",
                json!([{ "type": "text", "text": "请启动后台任务与子代理" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:02Z",
                "assistant",
                json!([
                    { "type": "tool_use", "id": "toolu_bg", "name": "Bash", "input": { "command": "sleep 1" } },
                    { "type": "tool_use", "id": "toolu_agent", "name": "Agent", "input": { "description": "审计模块", "subagent_type": "reviewer" } }
                ]),
                None,
            ),
            msg(
                "2026-08-05T00:00:03Z",
                "user",
                json!([{
                    "type": "text",
                    "text": "<task-notification><tool-use-id>toolu_bg</tool-use-id><summary>Background task completed.</summary></task-notification>"
                }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:04Z",
                "user",
                json!([{
                    "type": "text",
                    "text": "<task-notification><tool-use-id>toolu_agent</tool-use-id><summary>权限审查通过</summary></task-notification>"
                }]),
                Some(json!({ "isSynthetic": true })),
            ),
            msg(
                "2026-08-05T00:00:05Z",
                "user",
                json!([{ "type": "text", "text": "[Request interrupted by user]" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:06Z",
                "assistant",
                json!([{ "type": "text", "text": "全部处理完毕。" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:07Z",
                "user",
                json!([{ "type": "text", "text": "<system_message>系统触发</system_message>" }]),
                None,
            ),
            msg(
                "2026-08-05T00:00:08Z",
                "assistant",
                json!([{ "type": "text", "text": "系统回答" }]),
                None,
            ),
            json!({
                "timestamp": "2026-08-05T00:00:09Z",
                "type": "user",
                "isSidechain": true,
                "agentId": "inline1",
                "message": { "role": "user", "content": [{ "type": "text", "text": "inline check" }] }
            })
            .to_string(),
            json!({
                "timestamp": "2026-08-05T00:00:10Z",
                "type": "assistant",
                "isSidechain": true,
                "agentId": "inline1",
                "message": { "role": "assistant", "content": [{ "type": "text", "text": "inline done" }] }
            })
            .to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    fs::write(
        sub_dir.join("agent-rev1.jsonl"),
        [
            json!({
                "sessionId": "session-parent",
                "timestamp": "2026-08-05T00:00:02Z",
                "type": "user",
                "message": { "role": "user", "content": [{ "type": "text", "text": "执行权限审查" }] }
            })
            .to_string(),
            json!({
                "sessionId": "session-parent",
                "timestamp": "2026-08-05T00:00:03Z",
                "type": "assistant",
                "message": { "role": "assistant", "content": [{ "type": "text", "text": "子代理最终结论：安全" }] }
            })
            .to_string(),
        ]
        .join("\n"),
    )
    .unwrap();
    fs::write(
        sub_dir.join("agent-rev1.meta.json"),
        json!({ "toolUseId": "toolu_agent", "agentType": "reviewer", "description": "审计模块" })
            .to_string(),
    )
    .unwrap();

    let res = run_driver(
        "claude-code",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-parent" }),
    )
    .await;

    let parent = res
        .sessions
        .iter()
        .find(|s| s.external_id == "session-parent")
        .expect("parent session");
    assert_eq!(parent.turns.len(), 2);
    assert_eq!(parent.turns[0].prompt, "请启动后台任务与子代理");
    assert!(parent.turns[0].parts.iter().any(|p| p
        .text
        .as_deref()
        .is_some_and(|t| t.contains("leading context") && t.contains("leading meta note"))));
    assert!(parent.turns[0].parts.iter().any(|p| p
        .text
        .as_deref()
        .is_some_and(|t| t.contains("Background task completed")
            && t.contains("Request interrupted by user"))));
    assert_eq!(parent.turns[1].prompt_kind.as_deref(), Some("system"));
    assert_eq!(
        parent.turns[1].prompt_tag.as_deref(),
        Some("system_message")
    );

    let disk_child = res
        .sessions
        .iter()
        .find(|s| s.external_id == "session-parent:subagent:rev1")
        .expect("disk subagent child");
    assert_eq!(disk_child.user_visible, Some(false));
    assert_eq!(disk_child.execution_origin.as_deref(), Some("subagent"));
    assert!(disk_child.turns[0].prompt_kind.is_none());
    let purpose: Value =
        serde_json::from_str(disk_child.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(purpose["parent_turn_index"], 0);

    let inline_child = res
        .sessions
        .iter()
        .find(|s| s.external_id == "session-parent:subagent:inline1")
        .expect("inline sidechain child");
    assert_eq!(inline_child.user_visible, Some(false));
    assert_eq!(inline_child.turns[0].prompt, "inline check");

    let anchor = parent.turns[0]
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::Subagent)
        .expect("subagent anchor");
    let ameta = meta_of(anchor);
    assert_eq!(ameta["status"], "completed");
    assert!(ameta["report_summary"]
        .as_str()
        .unwrap()
        .contains("子代理最终结论：安全"));
}

#[tokio::test]
async fn claude_code_t3code_wrapper_claims_subagents_stitches_accounts_and_preserves_imports() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();

    let state_root = temp.path().join("t3/userdata");
    let acc1 = temp.path().join("claude-acc1/projects/proj");
    let acc2 = temp.path().join("claude-acc2/projects/proj");
    fs::create_dir_all(&state_root).unwrap();
    fs::create_dir_all(&acc1).unwrap();
    fs::create_dir_all(&acc2).unwrap();
    let sub_dir = acc1.join("nat-seg1/subagents");
    fs::create_dir_all(&sub_dir).unwrap();

    fs::write(
        state_root.join("settings.json"),
        json!({
            "providerInstances": {
                "claude-a": { "driver": "claude", "config": { "configDir": temp.path().join("claude-acc1") } },
                "claude-b": { "driver": "claude", "config": { "configDir": temp.path().join("claude-acc2") } }
            }
        })
        .to_string(),
    )
    .unwrap();

    // Native files
    fs::write(
        acc1.join("nat-seg1.jsonl"),
        [
            msg(
                "2026-11-25T01:00:00Z",
                "user",
                json!([{ "type": "text", "text": "<t3_code_instructions>noise</t3_code_instructions><user_request>Raw seg1</user_request>" }]),
                None,
            ),
            msg(
                "2026-11-25T01:00:05Z",
                "assistant",
                json!([{ "type": "tool_use", "id": "tu-sub", "name": "Agent", "input": { "description": "sub", "subagent_type": "helper" } }]),
                None,
            ),
        ]
        .join("\n"),
    )
    .unwrap();
    fs::write(
        sub_dir.join("agent-sub1.jsonl"),
        [
            json!({ "sessionId": "nat-seg1", "timestamp": "2026-11-25T01:00:06Z", "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": "sub prompt" }] } }).to_string(),
            json!({ "sessionId": "nat-seg1", "timestamp": "2026-11-25T01:00:07Z", "type": "assistant", "message": { "role": "assistant", "content": [{ "type": "text", "text": "sub result" }] } }).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();
    fs::write(
        sub_dir.join("agent-sub1.meta.json"),
        json!({ "toolUseId": "tu-sub", "agentType": "helper", "description": "sub" }).to_string(),
    )
    .unwrap();

    fs::write(
        acc2.join("nat-seg2.jsonl"),
        [
            msg(
                "2026-11-25T01:02:00Z",
                "user",
                json!([{ "type": "text", "text": "Raw seg2" }]),
                None,
            ),
            msg(
                "2026-11-25T01:02:05Z",
                "assistant",
                json!([{ "type": "text", "text": "seg2 ok" }]),
                None,
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    fs::write(
        acc1.join("nat-import.jsonl"),
        [
            msg(
                "2026-11-25T01:00:00Z",
                "user",
                json!([{ "type": "text", "text": "imported native" }]),
                None,
            ),
            msg(
                "2026-11-25T01:00:02Z",
                "assistant",
                json!([{ "type": "text", "text": "imp ok" }]),
                None,
            ),
        ]
        .join("\n"),
    )
    .unwrap();

    let db_path = state_root.join("statev2.sqlite");
    {
        let conn = create_t3_db(&db_path);
        insert_t3_thread(
            &conn,
            "tid-claude",
            "Stitched Claude",
            "claude",
            "claude-a",
            None,
            json!({}),
        );
        insert_t3_binding(
            &conn,
            "claude",
            "claude-a",
            "tid-claude",
            "nat-seg1",
            1,
            "2026-11-25T01:00:00Z",
        );
        insert_t3_binding(
            &conn,
            "claude",
            "claude-b",
            "tid-claude",
            "nat-seg2",
            2,
            "2026-11-25T01:02:00Z",
        );
        insert_t3_user_msg(&conn, "tid-claude", 1, "Clean T3 prompt");

        insert_t3_thread(
            &conn,
            "tid-del",
            "Deleted",
            "claude",
            "claude-a",
            Some("2026-11-25T03:00:00Z"),
            json!({}),
        );
        insert_t3_binding(
            &conn,
            "claude",
            "claude-a",
            "tid-del",
            "nat-deleted",
            1,
            "2026-11-25T01:00:00Z",
        );

        insert_t3_thread(
            &conn,
            "import:claude:nat-import",
            "Imported",
            "claude",
            "claude-a",
            None,
            json!({ "historyOrigin": "v1_import" }),
        );
        insert_t3_binding(
            &conn,
            "claude",
            "claude-a",
            "import:claude:nat-import",
            "nat-import",
            1,
            "2026-11-25T01:00:00Z",
        );

        insert_t3_thread(
            &conn,
            "tid-fork",
            "User fork",
            "claude",
            "claude-a",
            None,
            json!({ "lineage": { "relationshipToParent": "fork", "parentThreadId": "tid-claude" } }),
        );
        insert_t3_binding(
            &conn,
            "claude",
            "claude-a",
            "tid-fork",
            "nat-fork",
            1,
            "2026-11-25T01:00:00Z",
        );

        insert_t3_thread(
            &conn,
            "tid-delegate",
            "Delegated",
            "claude",
            "claude-a",
            None,
            json!({ "lineage": { "relationshipToParent": "subagent", "parentThreadId": "tid-claude", "delegatedFrom": "agent:lead" } }),
        );
        insert_t3_binding(
            &conn,
            "claude",
            "claude-a",
            "tid-delegate",
            "nat-delegate",
            1,
            "2026-11-25T01:00:00Z",
        );
    }

    let wrapper = load_t3code_wrapper();
    let ddir = driver_dir("claude-code");
    let dmanifest = load_manifest(&ddir);

    // 1. Native list with t3code_home claims nat-seg1 + its subagent sub1, keeps nat-import native!
    let list_res = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest: dmanifest.clone(),
            driver_dir: ddir.clone(),
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper.clone()],
            method: "list_sessions".to_string(),
            source: json!({
                "location": acc1,
                "config": { "t3code_home": state_root, "include_default_roots": false }
            }),
            params: json!({}),
            timeout: Duration::from_secs(20),
            memory_limit_bytes: 0,
            max_stack_size_bytes: 0,
            allowed_roots: vec![temp.path().to_path_buf()],
            cleaning_dir: Some(cleaning_dir.clone()),
            continuation_rules_override: None,
        },
        None,
        None,
    )
    .await
    .expect("claude-code wrapped list");

    let ids: Vec<&str> = list_res
        .run_result
        .session_descriptors
        .iter()
        .map(|d| d.external_id.as_str())
        .collect();
    assert!(ids.contains(&"t3code:tid-claude"));
    assert!(ids.contains(&"nat-import"));
    assert!(!ids.contains(&"nat-seg1"));
    assert!(!ids.iter().any(|id| id.contains("nat-seg1:subagent:sub1")));
    assert!(!ids.contains(&"t3code:tid-del"));

    // 2. Read stitched thread across acc1 + acc2 with remapped subagent child
    let read_res = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest: dmanifest,
            driver_dir: ddir,
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper],
            method: "read_session".to_string(),
            source: json!({
                "location": db_path,
                "config": { "include_default_roots": false }
            }),
            params: json!({ "session_id": "t3code:tid-claude" }),
            timeout: Duration::from_secs(20),
            memory_limit_bytes: 0,
            max_stack_size_bytes: 0,
            allowed_roots: vec![temp.path().to_path_buf()],
            cleaning_dir: Some(cleaning_dir),
            continuation_rules_override: None,
        },
        None,
        None,
    )
    .await
    .expect("claude-code wrapped read");

    let main = read_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-claude")
        .expect("stitched main session");
    assert_eq!(main.adapter_id, "claude-code");
    assert_eq!(main.session.turns.len(), 2);
    assert_eq!(main.session.turns[0].prompt, "Clean T3 prompt");
    assert_eq!(main.session.turns[1].prompt, "Raw seg2");

    let child = read_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-claude:subagent:sub1")
        .expect("remapped subagent child");
    assert_eq!(child.adapter_id, "claude-code");
    assert_eq!(child.session.user_visible, Some(false));
    let child_purpose: Value =
        serde_json::from_str(child.session.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(child_purpose["parent_external_id"], "t3code:tid-claude");
}

#[tokio::test]
async fn codebuddy_embedded_teammate_skiprun_routing_cb_summary_and_diffs() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let fixtures = temp.path().join("cb-fixtures");
    let sub_dir = fixtures.join("session-cb/subagents");
    fs::create_dir_all(&sub_dir).unwrap();

    // 1. Teammate-message system turns + custom attribute titles + neutral subagent
    fs::write(
        fixtures.join("session-cb.jsonl"),
        [
            json!({ "id": "u0", "sessionId": "session-cb", "timestamp": 1791000000000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "" }], "providerData": { "skipRun": true }, "cwd": "/project" }).to_string(),
            json!({ "id": "u1", "sessionId": "session-cb", "timestamp": 1791000001000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "@skill:implement-spec issue #389" }], "cwd": "/project" }).to_string(),
            json!({ "id": "fc-w", "sessionId": "session-cb", "timestamp": 1791000001500_i64, "type": "function_call", "name": "Write", "callId": "cw1", "arguments": { "file_path": "/project/a.txt", "content": "hello\n" }, "cwd": "/project" }).to_string(),
            json!({ "id": "fr-w", "sessionId": "session-cb", "timestamp": 1791000001600_i64, "type": "function_call_result", "callId": "cw1", "status": "completed", "output": "ok" }).to_string(),
            json!({ "id": "fc-e", "sessionId": "session-cb", "timestamp": 1791000001700_i64, "type": "function_call", "name": "Edit", "callId": "ce1", "arguments": { "file_path": "/project/b.txt", "old_string": "old", "new_string": "new" }, "cwd": "/project" }).to_string(),
            json!({ "id": "fr-e", "sessionId": "session-cb", "timestamp": 1791000001800_i64, "type": "function_call_result", "callId": "ce1", "status": "failed", "output": "permission denied" }).to_string(),
            json!({ "id": "fc-u", "sessionId": "session-cb", "timestamp": 1791000001850_i64, "type": "function_call", "name": "UnsupportedTool", "callId": "cu1", "arguments": {}, "cwd": "/project" }).to_string(),
            json!({ "id": "a1", "sessionId": "session-cb", "timestamp": 1791000002000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "Dispatching team." }], "providerData": { "model": "hunyuan-t1", "rawUsage": { "prompt_tokens": 80, "completion_tokens": 20 } }, "cwd": "/project" }).to_string(),
            json!({ "id": "u2", "sessionId": "session-cb", "timestamp": 1791000003000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<teammate-message teammate_id=\"explorer-389\" summary=\"Code map -> notes.md\">\nReport body\n</teammate-message>" }], "cwd": "/project" }).to_string(),
            json!({ "id": "a2", "sessionId": "session-cb", "timestamp": 1791000004000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "Got code map." }], "cwd": "/project" }).to_string(),
            json!({ "id": "u3", "sessionId": "session-cb", "timestamp": 1791000005000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<teammate-message teammate_id=\"system\" summary=\"impl-t4 completed\">\n[Auto]\n</teammate-message>" }], "cwd": "/project" }).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    fs::write(
        sub_dir.join("agent-child1.jsonl"),
        [
            json!({ "id": "s1", "sessionId": "child-uuid-1", "timestamp": 1791000006000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<teammate-message teammate_id=\"lead\" summary=\"brief\">delegation</teammate-message>" }], "cwd": "/project" }).to_string(),
            json!({ "id": "s2", "sessionId": "child-uuid-1", "timestamp": 1791000007000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "child round 1" }], "cwd": "/project" }).to_string(),
            json!({ "id": "s3", "sessionId": "child-uuid-1", "timestamp": 1791000008000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "env follow up" }], "cwd": "/project" }).to_string(),
            json!({ "id": "s4", "sessionId": "child-uuid-1", "timestamp": 1791000009000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "child round 2" }], "cwd": "/project" }).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    // 2. Large multiline cb_summary accordion capped at 64 KiB + ambient batching isolation
    let big_summary: String = (0..1800)
        .map(|i| format!("summary line {i}: {}", "x".repeat(60)))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        fixtures.join("session-cb-summary.jsonl"),
        [
            json!({ "id": "u1", "sessionId": "session-cb-summary", "timestamp": 1791000001000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "继续重构" }], "cwd": "/project" }).to_string(),
            json!({ "id": "fc1", "sessionId": "session-cb-summary", "timestamp": 1791000002000_i64, "type": "function_call", "name": "Read", "callId": "r1", "arguments": { "file_path": "/project/a.ts" }, "cwd": "/project" }).to_string(),
            json!({ "id": "usum", "sessionId": "session-cb-summary", "timestamp": 1791000003000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": format!("<cb_summary>\n{big_summary}\n</cb_summary>") }], "cwd": "/project" }).to_string(),
            json!({ "id": "fc2", "sessionId": "session-cb-summary", "timestamp": 1791000004000_i64, "type": "function_call", "name": "Read", "callId": "r2", "arguments": { "file_path": "/project/b.ts" }, "cwd": "/project" }).to_string(),
            json!({ "id": "a1", "sessionId": "session-cb-summary", "timestamp": 1791000005000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "完成。" }], "cwd": "/project" }).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    // 3. Multi-anchor lifecycle + unanchored res-* + pendingSummaryChildId across reasoning
    fs::write(
        fixtures.join("session-multi.jsonl"),
        [
            json!({ "id": "u1", "sessionId": "session-multi", "timestamp": 1791000000000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "开始并行审计" }], "cwd": "/project" }).to_string(),
            json!({ "id": "fc1", "sessionId": "session-multi", "timestamp": 1791000001000_i64, "type": "function_call", "name": "Agent", "callId": "ca1", "arguments": { "description": "审计A", "subagent_type": "res-1", "prompt": "A" }, "cwd": "/project" }).to_string(),
            json!({ "id": "fc2", "sessionId": "session-multi", "timestamp": 1791000002000_i64, "type": "function_call", "name": "Agent", "callId": "ca2", "arguments": { "description": "审计B", "subagent_type": "res-2", "prompt": "B" }, "cwd": "/project" }).to_string(),
            json!({ "id": "u2", "sessionId": "session-multi", "timestamp": 1791000003000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<teammate-message teammate_id=\"system\" summary=\"all workers completed\">[Auto]</teammate-message>" }], "cwd": "/project" }).to_string(),
            json!({ "id": "u3", "sessionId": "session-multi", "timestamp": 1791000004000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<teammate-message teammate_id=\"res-9\" summary=\"ghost report\">ghost</teammate-message>" }], "cwd": "/project" }).to_string(),
            json!({ "id": "a1", "sessionId": "session-multi", "timestamp": 1791000005000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "已派发。" }], "cwd": "/project" }).to_string(),
            json!({ "id": "u4", "sessionId": "session-multi", "timestamp": 1791000006000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<teammate-message teammate_id=\"res-1\" summary=\"审计A完成\">done A</teammate-message>" }], "cwd": "/project" }).to_string(),
            json!({ "id": "r1", "sessionId": "session-multi", "timestamp": 1791000007000_i64, "type": "reasoning", "summary": [{ "type": "summary_text", "text": "整理汇报" }], "cwd": "/project" }).to_string(),
            json!({ "id": "a2", "sessionId": "session-multi", "timestamp": 1791000008000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "最终汇总。" }], "cwd": "/project" }).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();

    let cb_res = run_driver(
        "codebuddy",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-cb" }),
    )
    .await;
    let parent = cb_res
        .sessions
        .iter()
        .find(|s| s.external_id == "session-cb")
        .expect("codebuddy parent");
    assert_eq!(parent.turns.len(), 2);
    assert!(parent.turns[0].prompt_kind.is_none());
    assert!(parent.turns[0]
        .parts
        .iter()
        .any(|p| p.kind == ConversationPartKind::FileChange
            && p.text.as_deref().unwrap().contains("a.txt")));
    assert!(!parent.turns[0]
        .parts
        .iter()
        .any(|p| p.kind == ConversationPartKind::FileChange
            && p.text.as_deref().unwrap().contains("b.txt")));
    assert!(parent.turns[0].parts.iter().any(|p| p
        .text
        .as_deref()
        .is_some_and(|t| t.contains("permission denied"))));
    assert_eq!(
        parent.turns[0].usage.as_ref().unwrap().provider.as_deref(),
        Some("tencent")
    );
    assert_eq!(parent.turns[1].prompt_kind.as_deref(), Some("system"));
    assert_eq!(
        parent.turns[1].prompt_tag.as_deref(),
        Some("teammate-message")
    );
    assert_eq!(
        parent.turns[1].title.as_deref(),
        Some("explorer-389: Code map -> notes.md")
    );
    let child = cb_res
        .sessions
        .iter()
        .find(|s| s.external_id == "child-uuid-1")
        .expect("codebuddy child folded");
    assert_eq!(child.turns.len(), 1);
    assert!(child.turns[0].prompt_kind.is_none());
    assert_eq!(child.user_visible, Some(false));

    let sum_res = run_driver(
        "codebuddy",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-cb-summary" }),
    )
    .await;
    let sum_part = sum_res.sessions[0].turns[0]
        .parts
        .iter()
        .find(|p| meta_of(p)["tag"] == "cb_summary")
        .expect("cb_summary part");
    assert_eq!(
        sum_part.content_card.as_ref().unwrap().renderer.as_deref(),
        Some("accordion")
    );
    assert_eq!(sum_part.text.as_deref().unwrap().len(), 64 * 1024);
    assert_eq!(meta_of(sum_part)["truncated"], true);

    let multi_res = run_driver(
        "codebuddy",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": fixtures }),
        json!({ "session_id": "session-multi" }),
    )
    .await;
    let multi = &multi_res.sessions[0];
    assert_eq!(multi.turns.len(), 2);
    let anchors: Vec<_> = multi.turns[0]
        .parts
        .iter()
        .filter(|p| p.kind == ConversationPartKind::Subagent)
        .collect();
    assert_eq!(anchors.len(), 2);
    for a in anchors {
        assert_eq!(meta_of(a)["status"], "completed");
    }
    assert_eq!(
        multi.turns[1].prompt_tag.as_deref(),
        Some("subagent-report")
    );
}

#[tokio::test]
async fn codebuddy_embedded_workbuddy_db_dedup_and_t3code_wrapper() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();

    // 1. WorkBuddy SQLite title index + canonical deduplication
    let wb_root = temp.path().join(".workbuddy");
    let old_dir = wb_root.join("projects/old-slug");
    let new_dir = wb_root.join("projects/repos-my-app");
    fs::create_dir_all(&old_dir).unwrap();
    fs::create_dir_all(&new_dir).unwrap();
    {
        let conn = Connection::open(wb_root.join("workbuddy.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, title TEXT, custom_title TEXT, cwd TEXT, deleted_at TEXT);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sessions VALUES ('dup-1', 'Default', 'WB Custom Title', '/repos/my-app', NULL)",
            [],
        )
        .unwrap();
    }
    let line_old = json!({ "id": "u1", "sessionId": "dup-1", "timestamp": 1791000001000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "old copy with extra padding padding padding" }], "cwd": "/old" }).to_string();
    let line_new = json!({ "id": "u1", "sessionId": "dup-1", "timestamp": 1791000001000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "new copy" }], "cwd": "/repos/my-app" }).to_string();
    fs::write(old_dir.join("dup-1.jsonl"), line_old).unwrap();
    fs::write(new_dir.join("dup-1.jsonl"), line_new).unwrap();

    let list_wb = run_driver(
        "codebuddy",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "list_sessions",
        json!({ "location": wb_root, "config": { "include_default_roots": false } }),
        json!({}),
    )
    .await;
    assert_eq!(list_wb.session_descriptors.len(), 1);
    assert!(list_wb.session_descriptors[0]
        .source_locator
        .as_deref()
        .unwrap()
        .contains("repos-my-app"));

    let read_wb = run_driver(
        "codebuddy",
        &cleaning_dir,
        vec![temp.path().to_path_buf()],
        "read_session",
        json!({ "location": wb_root, "config": { "include_default_roots": false } }),
        json!({ "session_id": "dup-1" }),
    )
    .await;
    assert_eq!(
        read_wb.sessions[0].title.as_deref(),
        Some("WB Custom Title")
    );
    assert_eq!(
        read_wb.sessions[0].execution_origin.as_deref(),
        Some("workbuddy")
    );

    // 2. CodeBuddy / WorkBuddy via unified wrappers/t3code/ with Cockpit isolated profile
    let state_root = temp.path().join("t3/userdata");
    let inst_dir = state_root.join("providers/cockpit/acpregistry/wb-acct1");
    let proj_dir = inst_dir.join("profile/projects/demo-app");
    fs::create_dir_all(&proj_dir).unwrap();
    fs::write(
        inst_dir.join("binding-meta.json"),
        json!({ "platform": "workbuddy", "displayName": "WorkBuddy Acct 1" }).to_string(),
    )
    .unwrap();
    let nat_uuid = "11111111-2222-3333-4444-555555555555";
    fs::write(
        proj_dir.join(format!("{nat_uuid}.jsonl")),
        [
            json!({ "id": "u1", "sessionId": nat_uuid, "timestamp": 1791000001000_i64, "type": "message", "role": "user", "content": [{ "type": "input_text", "text": "<t3_code_instructions>shell</t3_code_instructions><user_request>raw wb</user_request>" }], "cwd": "/repos/demo-app" }).to_string(),
            json!({ "id": "a1", "sessionId": nat_uuid, "timestamp": 1791000002000_i64, "type": "message", "role": "assistant", "content": [{ "type": "text", "text": "wb reply" }], "cwd": "/repos/demo-app" }).to_string(),
        ]
        .join("\n"),
    )
    .unwrap();
    let db_path = state_root.join("statev2.sqlite");
    {
        let conn = create_t3_db(&db_path);
        insert_t3_thread(
            &conn,
            "tid-wb",
            "WorkBuddy Thread",
            "acpRegistry",
            "workbuddy",
            None,
            json!({}),
        );
        insert_t3_binding(
            &conn,
            "acpRegistry",
            "workbuddy",
            "tid-wb",
            nat_uuid,
            1,
            "2026-11-25T01:00:00Z",
        );
        insert_t3_user_msg(&conn, "tid-wb", 1, "Clean WB prompt");

        // Payload-only deleted thread must be excluded
        insert_t3_thread(
            &conn,
            "tid-wb-del",
            "Deleted in payload",
            "acpRegistry",
            "workbuddy",
            None,
            json!({ "deletedAt": "2026-11-25T03:00:00Z" }),
        );
        insert_t3_binding(
            &conn,
            "acpRegistry",
            "workbuddy",
            "tid-wb-del",
            "99999999-2222-3333-4444-555555555555",
            1,
            "2026-11-25T01:00:00Z",
        );
    }

    let wrapper = load_t3code_wrapper();
    let ddir = driver_dir("codebuddy");
    let dmanifest = load_manifest(&ddir);

    let read_t3 = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest: dmanifest,
            driver_dir: ddir,
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper],
            method: "read_session".to_string(),
            source: json!({ "location": db_path, "config": { "include_default_roots": false } }),
            params: json!({ "session_id": "t3code:tid-wb" }),
            timeout: Duration::from_secs(20),
            memory_limit_bytes: 0,
            max_stack_size_bytes: 0,
            allowed_roots: vec![temp.path().to_path_buf()],
            cleaning_dir: Some(cleaning_dir),
            continuation_rules_override: None,
        },
        None,
        None,
    )
    .await
    .expect("codebuddy wrapped read");

    let wb_main = read_t3
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-wb")
        .expect("workbuddy t3 session");
    assert_eq!(wb_main.adapter_id, "codebuddy");
    assert_eq!(
        wb_main.session.execution_origin.as_deref(),
        Some("workbuddy-t3code")
    );
    assert_eq!(wb_main.session.turns[0].prompt, "Clean WB prompt");
    assert!(!read_t3
        .attributed_sessions
        .iter()
        .any(|s| s.session.external_id == "t3code:tid-wb-del"));
}

#[tokio::test]
async fn codebuddy_leading_system_reminder_with_teammate_message_opens_turn() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let root = temp
        .path()
        .join(".workbuddy/projects/my-repo/parent-1/subagents");
    fs::create_dir_all(&root).unwrap();
    let sub_path = root.join("agent-team-1.jsonl");
    let lines = [
        json!({
            "type": "message",
            "role": "user",
            "sessionId": "sub-team-001",
            "cwd": "/Users/dev/my-repo",
            "timestamp": "2026-12-01T00:00:00Z",
            "content": [
                { "type": "input_text", "text": "<system-reminder data-role=\"team-context\">\n# Agent Teammate Communication\n</system-reminder>" },
                { "type": "input_text", "text": "<teammate-message teammate_id=\"team-lead\" summary=\"Implement task #429\">\nPlease implement #429.\n</teammate-message>" }
            ]
        }),
        json!({
            "type": "message",
            "role": "assistant",
            "sessionId": "sub-team-001",
            "timestamp": "2026-12-01T00:00:05Z",
            "content": [{ "type": "output_text", "text": "Implemented task #429." }]
        }),
    ];
    fs::write(
        &sub_path,
        lines
            .iter()
            .map(|v| serde_json::to_string(v).unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();

    let ddir = driver_dir("codebuddy");
    let dmanifest = load_manifest(&ddir);
    let mut req = EmbeddedJsRequest::for_driver(
        ddir,
        "driver.mjs".to_string(),
        "read_session".to_string(),
        json!({ "location": sub_path, "config": { "include_default_roots": false } }),
        json!({ "session_id": "sub-team-001", "source_locator": sub_path }),
        Some(dmanifest),
        Duration::from_secs(15),
    );
    req.cleaning_dir = Some(cleaning_dir);
    req.allowed_roots.push(temp.path().to_path_buf());
    let res = run_embedded_js_driver(req, None, None)
        .await
        .expect("codebuddy team subagent read");
    assert_eq!(res.sessions.len(), 1, "team subagent must not be dropped");
    assert_eq!(res.sessions[0].external_id, "sub-team-001");
    assert!(!res.sessions[0].turns.is_empty());
    assert!(res.sessions[0].turns[0].parts.iter().any(|p| p
        .text
        .as_deref()
        .is_some_and(|t| t.contains("Implemented task #429."))));
}
