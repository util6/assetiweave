//! Integration tests for the pure-source `builtin-assets/adapters/drivers/opencode/`
//! embedded JS driver and its integration with shared `cleaning/` and `wrappers/t3code/`.
//!
//! Covers all external behavior scenarios from `scripts/opencode-conversation-adapter.test.mjs`
//! and `scripts/opencode-t3code-host.test.mjs` on the single embedded QuickJS engine.

use super::*;
use conversations::{
    import_conversation_sessions_sqlx, load_conversation_session_detail_sqlx,
    run_embedded_js_driver, run_wrapped_embedded_js, upsert_conversation_adapter_sqlx,
    upsert_conversation_stream_sqlx, validate_conversation_adapter_package_dir,
    ActiveWrapperPackage, ConversationAdapterManifest, ConversationPartKind,
    ConversationSourceKind, ConversationStream, EmbeddedJsRequest, NormalizedConversationSession,
    WrappedDriverRequest,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

fn opencode_driver_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/drivers/opencode")
}

fn t3code_wrapper_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/wrappers/t3code")
}

fn load_driver_manifest() -> ConversationAdapterManifest {
    let text = fs::read_to_string(opencode_driver_dir().join("conversation-adapter.json"))
        .expect("read opencode driver manifest");
    serde_json::from_str(&text).expect("parse opencode driver manifest")
}

fn load_t3code_wrapper() -> ActiveWrapperPackage {
    let dir = t3code_wrapper_dir();
    let text = fs::read_to_string(dir.join("conversation-adapter.json"))
        .expect("read t3code wrapper manifest");
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&text).expect("parse t3code wrapper manifest");
    ActiveWrapperPackage {
        manifest,
        manifest_dir: dir,
        entry: "wrapper.mjs".to_string(),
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
        opencode_driver_dir(),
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
        .expect("run embedded opencode driver")
}

async fn run_wrapped(
    method: &str,
    source: Value,
    params: Value,
    extra_allowed_roots: Vec<PathBuf>,
) -> conversations::WrappedRunResult {
    let driver_manifest = load_driver_manifest();
    let req = WrappedDriverRequest {
        driver_manifest,
        driver_dir: opencode_driver_dir(),
        driver_entry: "driver.mjs".to_string(),
        wrappers: vec![load_t3code_wrapper()],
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
        .expect("run wrapped opencode + t3code")
}

fn create_legacy_db(db_path: &Path) -> Connection {
    let conn = Connection::open(db_path).expect("open legacy opencode sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);
        CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);
        CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, data TEXT);
        "#,
    )
    .expect("create legacy opencode schema");
    conn
}

fn create_sqlite_schema_db(db_path: &Path) -> Connection {
    let conn = Connection::open(db_path).expect("open normalized opencode sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE session_v2 (
            id TEXT PRIMARY KEY,
            project_id TEXT,
            parent_id TEXT,
            title TEXT,
            directory TEXT,
            time_created INTEGER,
            time_updated INTEGER
        );
        CREATE TABLE session_message (
            id TEXT PRIMARY KEY,
            session_id TEXT,
            type TEXT,
            seq INTEGER,
            time_created INTEGER,
            time_updated INTEGER,
            data TEXT
        );
        CREATE TABLE session_part (
            message_id TEXT,
            session_id TEXT,
            ordinal INTEGER,
            type TEXT,
            call_id TEXT,
            time_created INTEGER,
            time_updated INTEGER,
            data TEXT,
            PRIMARY KEY (message_id, ordinal)
        );
        "#,
    )
    .expect("create normalized opencode schema");
    conn
}

fn create_t3_db(db_path: &Path) -> Connection {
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
    conn
}

fn insert_t3_thread(
    conn: &Connection,
    thread_id: &str,
    title: &str,
    instance_id: &str,
    worktree_path: &str,
    deleted_at: Option<&str>,
    payload_extra: Value,
) {
    let mut payload = json!({
        "id": thread_id,
        "title": title,
        "deletedAt": deleted_at,
        "providerInstanceId": instance_id,
        "worktreePath": worktree_path
    });
    if let (Some(dst), Some(src)) = (payload.as_object_mut(), payload_extra.as_object()) {
        for (k, v) in src {
            dst.insert(k.clone(), v.clone());
        }
    }
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_threads
           (thread_id, project_id, title, default_provider, created_at, updated_at, deleted_at, payload_json, provider_instance_id, worktree_path)
           VALUES (?1, 'proj-1', ?2, 'opencode', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?3, ?4, ?5, ?6)"#,
        rusqlite::params![thread_id, title, deleted_at, payload.to_string(), instance_id, worktree_path],
    )
    .unwrap();
}

fn insert_t3_opencode_binding(
    conn: &Connection,
    thread_id: &str,
    instance_id: &str,
    native_id: &str,
    ordinal: i64,
    node_id_override: Option<&str>,
    run_id_override: Option<&str>,
) {
    let pt_id = format!(
        "provider-thread:provider:opencode:provider-instance:{instance_id}:native-thread:{native_id}"
    );
    let pt_payload = json!({
        "id": pt_id,
        "driver": "opencode",
        "providerInstanceId": instance_id,
        "nativeThreadRef": { "driver": "opencode", "nativeId": native_id }
    });
    conn.execute(
        r#"INSERT OR IGNORE INTO orchestration_v2_projection_provider_threads
           (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
           VALUES (?1, ?2, 'opencode', '2026-11-25T02:00:00Z', ?3, 'opencode', ?4)"#,
        rusqlite::params![pt_id, thread_id, pt_payload.to_string(), instance_id],
    )
    .unwrap();
    let run_id = run_id_override
        .map(str::to_string)
        .unwrap_or_else(|| format!("run:thread:{thread_id}:ordinal:{ordinal}"));
    let node_id = node_id_override.map(str::to_string).unwrap_or_else(|| {
        format!("node:run:run%3Athread%3A{thread_id}%3Aordinal%3A{ordinal}:root")
    });
    let turn_id = format!("provider-turn:provider:opencode:native-turn:{native_id}:turn:{ordinal}");
    let turn_payload = json!({
        "nativeTurnRef": { "driver": "opencode", "nativeId": format!("{native_id}:turn:{ordinal}") },
        "runId": run_id,
        "nodeId": node_id
    });
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_provider_turns
           (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json, provider_instance_id)
           VALUES (?1, ?2, ?3, ?4, ?5, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:00:30Z', ?6, ?7)"#,
        rusqlite::params![
            turn_id,
            thread_id,
            pt_id,
            node_id,
            ordinal,
            turn_payload.to_string(),
            instance_id
        ],
    )
    .unwrap();
}

fn insert_t3_user_message(
    conn: &Connection,
    msg_id: &str,
    thread_id: &str,
    ordinal: i64,
    node_id: &str,
    text: &str,
) {
    let payload = json!({ "text": text, "createdBy": "user", "creationSource": "web" });
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_messages
           (message_id, thread_id, run_id, node_id, role, created_at, updated_at, payload_json)
           VALUES (?1, ?2, ?3, ?4, 'user', '2026-11-25T01:00:00Z', '2026-11-25T01:00:00Z', ?5)"#,
        rusqlite::params![
            msg_id,
            thread_id,
            format!("run:thread:{thread_id}:ordinal:{ordinal}"),
            node_id,
            payload.to_string(),
        ],
    )
    .unwrap();
}

fn meta_of(part: &conversations::NormalizedConversationPart) -> Value {
    part.metadata_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .unwrap_or_else(|| json!({}))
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

#[test]
fn opencode_driver_package_is_pure_source_without_version_suffix_or_copies() {
    let driver_dir = opencode_driver_dir();
    let pkg = validate_conversation_adapter_package_dir(&driver_dir)
        .expect("validate opencode embedded driver package");
    assert_eq!(pkg.manifest.runtime.protocol.as_str(), "embedded-js");
    assert_eq!(
        pkg.adapter_validation.manifest.app_kind.as_deref(),
        Some("opencode")
    );
    let ambient_kind = pkg
        .adapter_validation
        .manifest
        .card_kinds
        .iter()
        .find(|k| k.id == "opencode.ambient")
        .expect("opencode.ambient declared");
    assert!(
        ambient_kind
            .allowed_renderers
            .iter()
            .any(|r| r == "accordion"),
        "opencode.ambient must allow accordion renderer"
    );

    let mut files = Vec::new();
    collect_files(&driver_dir, &mut files);
    assert!(driver_dir.join("raw/session-turns-sqlite.mjs").is_file());
    assert!(driver_dir.join("raw/session-turns-json.mjs").is_file());

    for file in files {
        let name = file.file_name().unwrap().to_string_lossy();
        assert!(
            !name.contains("-v1")
                && !name.contains("-v2")
                && !name.contains("_v1")
                && !name.contains("_v2"),
            "driver filename must not carry version suffix: {name}"
        );
        if file.extension().and_then(|e| e.to_str()) == Some("mjs") {
            let content = fs::read_to_string(&file).expect("read mjs");
            let code_lines: Vec<&str> = content
                .lines()
                .map(str::trim_start)
                .filter(|line| {
                    !line.starts_with("//") && !line.starts_with("/*") && !line.starts_with('*')
                })
                .collect();
            for line in code_lines {
                let is_import_line = line.starts_with("import ")
                    || line.starts_with("export ")
                    || line.contains("import(")
                    || line.contains("require(");
                if !is_import_line {
                    continue;
                }
                assert!(
                    !line.contains("node:"),
                    "driver module must have zero node:* imports ({}): {line}",
                    file.display()
                );
                assert!(
                    !line.contains("cleaning/") && !line.contains("wrappers/"),
                    "driver module must not import cleaning/ or wrappers/ ({}): {line}",
                    file.display()
                );
            }
        }
    }
}

#[tokio::test]
async fn opencode_legacy_json_handles_diffs_shells_and_budget_degradation() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("opencode.db");
    let conn = create_legacy_db(&db_path);

    let summary_diff = json!({
        "role": "user",
        "time": { "created": "2026-08-06T00:00:00Z" },
        "summary": {
            "diffs": [
                { "file": "src/main.ts", "status": "modified", "patch": "@@ -1 +1 @@\n-old\n+new" },
                { "before": "x".repeat(4096), "after": "small" }
            ]
        }
    });
    conn.execute("INSERT INTO session VALUES ('ses-diff', 'Diff Fixture', '/tmp/project', '2026-08-06T00:00:02Z', NULL)", []).unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('m-u', 'ses-diff', ?1)",
        [summary_diff.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('p-u', 'm-u', 'ses-diff', ?1)",
        [json!({ "type": "text", "text": "修改入口文件" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('m-a', 'ses-diff', ?1)",
        [
            json!({ "role": "assistant", "time": { "created": "2026-08-06T00:00:01Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute("INSERT INTO part VALUES ('p-todo', 'm-a', 'ses-diff', ?1)", [json!({ "type": "tool", "tool": "todowrite", "callID": "todo-1", "state": { "status": "completed", "output": "更新任务列表", "title": "1 todos" } }).to_string()]).unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('p-patch', 'm-a', 'ses-diff', ?1)",
        [json!({ "type": "patch", "hash": "patch-hash", "files": ["src/main.ts"] }).to_string()],
    )
    .unwrap();

    // Aggregated shell command kept intact without shell_execution_projection.
    let shell_cmd = "printf '%s\\n' '--- inspect ---' && rg 'quoted && value' ./src | sed 's/;/|/' && git status --short > /tmp/status.txt";
    conn.execute("INSERT INTO session VALUES ('ses-shell', 'Shell Fixture', '/tmp/project', '2026-08-06T00:00:03Z', NULL)", []).unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('ms-u', 'ses-shell', ?1)",
        [json!({ "role": "user", "time": { "created": "2026-08-06T00:00:00Z" } }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('ps-u', 'ms-u', 'ses-shell', ?1)",
        [json!({ "type": "text", "text": "检查工作区" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('ms-a', 'ses-shell', ?1)",
        [
            json!({ "role": "assistant", "time": { "created": "2026-08-06T00:00:01Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute("INSERT INTO part VALUES ('ps-cmd', 'ms-a', 'ses-shell', ?1)", [json!({ "type": "tool", "command": shell_cmd, "output": "Error: failed", "callID": "opencode-shell-projection", "status": "failed", "exit_code": 1 }).to_string()]).unwrap();

    // Oversized patch budget degradation fixture.
    let big_patch = format!("@@ -1 +1 @@\n{}", "+line\n".repeat(200));
    let budget_summary = json!({
        "role": "user",
        "time": { "created": "2026-08-06T00:00:00Z" },
        "summary": {
            "diffs": [
                { "file": "src/a.ts", "status": "modified", "patch": big_patch },
                { "file": "src/b.ts", "status": "modified", "patch": big_patch }
            ]
        }
    });
    conn.execute("INSERT INTO session VALUES ('ses-budget', 'Budget Fixture', '/tmp/project', '2026-08-06T00:00:04Z', NULL)", []).unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mb-u', 'ses-budget', ?1)",
        [budget_summary.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pb-u', 'mb-u', 'ses-budget', ?1)",
        [json!({ "type": "text", "text": "测试超载降级" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mb-a', 'ses-budget', ?1)",
        [
            json!({ "role": "assistant", "time": { "created": "2026-08-06T00:00:01Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pb-patch', 'mb-a', 'ses-budget', ?1)",
        [
            json!({ "type": "patch", "hash": "patch-hash", "files": ["src/a.ts", "src/b.ts"] })
                .to_string(),
        ],
    )
    .unwrap();
    drop(conn);

    let source = json!({ "kind": "sqlite", "location": db_path });
    let diff_res = run_driver(
        "read_session",
        source.clone(),
        json!({ "session_id": "ses-diff" }),
        vec![],
    )
    .await;
    let diff_parts = &diff_res.sessions[0].turns[0].parts;
    assert_eq!(diff_parts.len(), 2);
    assert_eq!(diff_parts[0].kind, ConversationPartKind::Tool);
    assert_eq!(
        diff_parts[0]
            .content_card
            .as_ref()
            .unwrap()
            .renderer
            .as_deref(),
        Some("terminal_output")
    );
    assert_eq!(meta_of(&diff_parts[0])["execution_kind"], "unclassified");
    assert_eq!(diff_parts[1].kind, ConversationPartKind::FileChange);
    assert_eq!(
        diff_parts[1].content_card.as_ref().unwrap().kind,
        "opencode.file-change"
    );
    assert!(diff_parts[1]
        .text
        .as_deref()
        .unwrap()
        .contains("diff --git a/src/main.ts b/src/main.ts"));
    assert!(!diff_parts[1].text.as_deref().unwrap().contains("xxxxxxxx"));

    let shell_res = run_driver(
        "read_session",
        source,
        json!({ "session_id": "ses-shell" }),
        vec![],
    )
    .await;
    let shell_parts = &shell_res.sessions[0].turns[0].parts;
    assert_eq!(shell_parts.len(), 2);
    assert_eq!(shell_parts[0].command.as_deref(), Some(shell_cmd));
    assert_eq!(shell_parts[1].text.as_deref(), Some("Error: failed"));
    assert!(meta_of(&shell_parts[0])
        .get("shell_execution_projection")
        .is_none());

    let budget_source = json!({
        "kind": "sqlite",
        "location": db_path,
        "config": { "patch_budget_bytes": 500 }
    });
    let budget_res = run_driver(
        "read_session",
        budget_source,
        json!({ "session_id": "ses-budget" }),
        vec![],
    )
    .await;
    assert!(
        budget_res
            .warnings
            .iter()
            .any(|w| w.contains("OpenCode summary diff content reduced")),
        "expected warning on patch budget degradation, got {:?}",
        budget_res.warnings
    );
    let reduced_part = budget_res.sessions[0].turns[0]
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::FileChange)
        .expect("file_change part");
    let reduced_text = reduced_part.text.as_deref().unwrap();
    assert!(reduced_text.contains("# File changes reduced: patch payload exceeded safety budget"));
    assert!(reduced_text.contains("- src/a.ts"));
    assert!(reduced_text.contains("- src/b.ts"));
    assert!(reduced_text.contains("[Content truncated]"));
    let meta = meta_of(reduced_part);
    assert_eq!(meta["truncated"], true);
    assert_eq!(meta["content_reduced"], true);
    assert_eq!(meta["original_file_count"], 2);
    assert_eq!(meta["retained_representation"], "file_paths_and_statistics");
}

#[tokio::test]
async fn opencode_legacy_json_subagents_usage_and_dispatch_fallback() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("opencode.db");
    let conn = create_legacy_db(&db_path);

    // Parent + linked child with role suffix + subsequent human turn + token usage accumulation.
    conn.execute("INSERT INTO session VALUES ('ses-parent', '主任务', '/tmp/project', '2026-08-06T00:00:20Z', NULL)", []).unwrap();
    conn.execute("INSERT INTO session VALUES ('ses-child-1', '代码审查子代理 (@general subagent)', '/tmp/project', '2026-08-06T00:00:04Z', 'ses-parent')", []).unwrap();
    conn.execute("INSERT INTO session VALUES ('ses-child-2', '无后缀任务', '/tmp/project', '2026-08-06T00:00:06Z', 'ses-parent')", []).unwrap();

    conn.execute(
        "INSERT INTO message VALUES ('mp1', 'ses-parent', ?1)",
        [json!({ "role": "user", "time": { "created": "2026-08-06T00:00:00Z" } }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pp1', 'mp1', 'ses-parent', ?1)",
        [json!({ "type": "text", "text": "派发子任务" }).to_string()],
    )
    .unwrap();
    conn.execute("INSERT INTO message VALUES ('mp2', 'ses-parent', ?1)", [json!({
        "role": "assistant",
        "providerID": "anthropic",
        "modelID": "claude-sonnet-4",
        "tokens": { "input": 100, "output": 40, "reasoning": 5, "cache": { "read": 200, "write": 10 } },
        "cost": 0.12,
        "currency": "usd",
        "time": { "created": "2026-08-06T00:00:01Z" }
    }).to_string()]).unwrap();
    conn.execute("INSERT INTO part VALUES ('pp2', 'mp2', 'ses-parent', ?1)", [json!({
        "type": "tool", "tool": "task", "callID": "call-sub-1",
        "state": { "status": "completed", "input": { "prompt": "review code", "subagent_type": "general" }, "metadata": { "sessionId": "ses-child-1" }, "output": "reviewed" }
    }).to_string()]).unwrap();
    // Second task without sessionId metadata pairs by dispatch order.
    conn.execute("INSERT INTO part VALUES ('pp3', 'mp2', 'ses-parent', ?1)", [json!({
        "type": "tool", "tool": "task", "callID": "call-sub-2",
        "state": { "status": "completed", "input": { "prompt": "follow-up check" }, "output": "checked" }
    }).to_string()]).unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mp3', 'ses-parent', ?1)",
        [json!({
            "role": "assistant",
            "tokens": { "input": 50, "output": 20 },
            "cost": 0.03,
            "currency": "USD",
            "time": { "created": "2026-08-06T00:00:08Z" }
        })
        .to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pp4', 'mp3', 'ses-parent', ?1)",
        [json!({ "type": "text", "text": "汇总完成。" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mp4', 'ses-parent', ?1)",
        [json!({ "role": "user", "time": { "created": "2026-08-06T00:00:12Z" } }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pp5', 'mp4', 'ses-parent', ?1)",
        [json!({ "type": "text", "text": "继续下一问" }).to_string()],
    )
    .unwrap();
    conn.execute("INSERT INTO message VALUES ('mp5', 'ses-parent', ?1)", [json!({
        "role": "assistant",
        "tokens": { "input": 0, "output": 0, "reasoning": 0, "cache": { "read": 0, "write": 0 } },
        "time": { "created": "2026-08-06T00:00:13Z" }
    }).to_string()]).unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pp6', 'mp5', 'ses-parent', ?1)",
        [json!({ "type": "text", "text": "零用量回复。" }).to_string()],
    )
    .unwrap();

    // Child 1: multi-round hidden session.
    conn.execute(
        "INSERT INTO message VALUES ('mc1-u1', 'ses-child-1', ?1)",
        [json!({ "role": "user", "time": { "created": "2026-08-06T00:00:02Z" } }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pc1-u1', 'mc1-u1', 'ses-child-1', ?1)",
        [
            json!({ "type": "text", "text": "<system-reminder>keep neutral</system-reminder>" })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mc1-a1', 'ses-child-1', ?1)",
        [
            json!({ "role": "assistant", "time": { "created": "2026-08-06T00:00:03Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pc1-a1', 'mc1-a1', 'ses-child-1', ?1)",
        [json!({ "type": "text", "text": "子代理结论：无阻塞。" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mc1-u2', 'ses-child-1', ?1)",
        [
            json!({ "role": "user", "time": { "created": "2026-08-06T00:00:03.500Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pc1-u2', 'mc1-u2', 'ses-child-1', ?1)",
        [json!({ "type": "text", "text": "补充检查" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mc1-a2', 'ses-child-1', ?1)",
        [
            json!({ "role": "assistant", "time": { "created": "2026-08-06T00:00:04Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pc1-a2', 'mc1-a2', 'ses-child-1', ?1)",
        [json!({ "type": "text", "text": "补充检查通过。" }).to_string()],
    )
    .unwrap();

    // Child 2: whitespace-only delegation prompt + no role suffix.
    conn.execute(
        "INSERT INTO message VALUES ('mc2-u1', 'ses-child-2', ?1)",
        [json!({ "role": "user", "time": { "created": "2026-08-06T00:00:05Z" } }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pc2-u1', 'mc2-u1', 'ses-child-2', ?1)",
        [json!({ "type": "text", "text": "   \n  " }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mc2-a1', 'ses-child-2', ?1)",
        [
            json!({ "role": "assistant", "time": { "created": "2026-08-06T00:00:06Z" } })
                .to_string(),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pc2-a1', 'mc2-a1', 'ses-child-2', ?1)",
        [json!({ "type": "text", "text": "fallback ok" }).to_string()],
    )
    .unwrap();
    drop(conn);

    let res = run_driver(
        "read_session",
        json!({ "kind": "sqlite", "location": db_path }),
        json!({ "session_id": "ses-parent" }),
        vec![],
    )
    .await;
    assert_eq!(res.sessions.len(), 3);
    let parent = res
        .sessions
        .iter()
        .find(|s| s.external_id == "ses-parent")
        .unwrap();
    assert_eq!(parent.turns.len(), 2);
    assert_eq!(parent.turns[1].prompt, "继续下一问");
    assert!(
        parent.turns[1].usage.is_none(),
        "all-zero usage must be omitted"
    );

    let usage = parent.turns[0]
        .usage
        .as_ref()
        .expect("accumulated turn usage");
    assert_eq!(usage.input_tokens, 150);
    assert_eq!(usage.output_tokens, 60);
    assert_eq!(usage.reasoning_tokens, 5);
    assert_eq!(usage.cache_read_tokens, 200);
    assert_eq!(usage.cache_write_tokens, 10);
    assert_eq!(usage.provider.as_deref(), Some("anthropic"));
    assert!((usage.host_reported_cost.unwrap() - 0.15).abs() < 1e-6);
    assert_eq!(usage.host_reported_currency.as_deref(), Some("USD"));

    let anchors: Vec<_> = parent.turns[0]
        .parts
        .iter()
        .filter(|p| p.kind == ConversationPartKind::Subagent)
        .collect();
    assert_eq!(anchors.len(), 2);
    assert_eq!(meta_of(anchors[0])["child_external_id"], "ses-child-1");
    assert_eq!(meta_of(anchors[0])["agent_role"], "general");
    assert_eq!(meta_of(anchors[1])["child_external_id"], "ses-child-2");

    let child1 = res
        .sessions
        .iter()
        .find(|s| s.external_id == "ses-child-1")
        .unwrap();
    assert_eq!(child1.user_visible, Some(false));
    assert_eq!(child1.execution_origin.as_deref(), Some("subagent"));
    assert_eq!(child1.title.as_deref(), Some("代码审查子代理"));
    assert_eq!(child1.turns.len(), 2);
    assert!(
        child1.turns[0].prompt_kind.is_none(),
        "child delegation prompt must stay neutral"
    );
    let purpose1: Value =
        serde_json::from_str(child1.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(purpose1["parent_external_id"], "ses-parent");
    assert_eq!(purpose1["parent_turn_index"], 0);
    assert_eq!(purpose1["agent_role"], "general");

    let child2 = res
        .sessions
        .iter()
        .find(|s| s.external_id == "ses-child-2")
        .unwrap();
    assert!(
        !child2.turns[0].prompt.trim().is_empty(),
        "child prompt must not be empty"
    );
    let purpose2: Value =
        serde_json::from_str(child2.execution_purpose.as_deref().unwrap()).unwrap();
    assert!(purpose2.get("agent_role").is_none());
}

#[tokio::test]
async fn opencode_ambient_batching_isolates_failures_and_routes_omo_and_final_answers() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("opencode.db");
    let conn = create_legacy_db(&db_path);

    // Ambient batch + failure isolation.
    conn.execute("INSERT INTO session VALUES ('ses-amb', 'Ambient', '/tmp/project', '2026-08-06T00:00:05Z', NULL)", []).unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('ma-u', 'ses-amb', ?1)",
        [json!({ "role": "user" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pa-u', 'ma-u', 'ses-amb', ?1)",
        [json!({ "type": "text", "text": "探查代码" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('ma-a', 'ses-amb', ?1)",
        [json!({ "role": "assistant" }).to_string()],
    )
    .unwrap();
    for (id, payload) in [
        (
            "pa-1",
            json!({ "type": "tool", "tool": "read", "callID": "oc-read-1", "state": { "status": "completed", "input": { "filePath": "/tmp/project/src/a.ts", "offset": 1, "limit": 25 }, "output": "const a = 1;" } }),
        ),
        (
            "pa-2",
            json!({ "type": "tool", "tool": "grep", "callID": "oc-grep-2", "state": { "status": "completed", "input": { "pattern": "auth", "path": "/tmp/project/src" }, "output": "src/a.ts:1" } }),
        ),
        (
            "pa-3",
            json!({ "type": "tool", "tool": "bash", "callID": "oc-bash-3", "state": { "status": "completed", "input": { "command": "rg -n \"foo\" src 2>/dev/null | head -n 40", "cwd": "/tmp/project" }, "output": "src/b.ts:2", "metadata": { "exit": 0 } } }),
        ),
        (
            "pa-4",
            json!({ "type": "tool", "tool": "read", "callID": "oc-fail", "text": "ENOENT: missing", "state": { "status": "error", "input": { "filePath": "/tmp/project/src/missing.ts" }, "output": "ENOENT: missing" } }),
        ),
        (
            "pa-5",
            json!({ "type": "tool", "tool": "glob", "callID": "oc-glob-4", "state": { "status": "completed", "input": { "pattern": "*.rs", "path": "/tmp/project/src" }, "output": "src/main.rs" } }),
        ),
    ] {
        conn.execute(
            "INSERT INTO part VALUES (?1, 'ma-a', 'ses-amb', ?2)",
            [id, &payload.to_string()],
        )
        .unwrap();
    }

    // Final answer + synthetic / ignored / OMO routing + subagent callback identity match.
    conn.execute("INSERT INTO session VALUES ('ses-omo', 'OMO Fixture', '/tmp/project', '2026-08-06T00:00:30Z', NULL)", []).unwrap();
    for (mid, role, parts) in [
        (
            "m0",
            "user",
            vec![
                json!({ "type": "text", "text": "<!-- OMO_INTERNAL_INITIATOR -->\nStandalone bootstrap" }),
            ],
        ),
        (
            "m0a",
            "assistant",
            vec![json!({ "type": "text", "text": "Bootstrap answer" })],
        ),
        (
            "m1",
            "user",
            vec![json!({ "type": "text", "text": "请确认配置" })],
        ),
        (
            "m2",
            "assistant",
            vec![json!({ "type": "text", "text": "配置已确认，请选择下一步。" })],
        ),
        (
            "m3",
            "assistant",
            vec![
                json!({ "type": "tool", "tool": "question", "callID": "q-1", "state": { "status": "pending", "input": { "questions": [{ "question": "继续吗" }] } } }),
            ],
        ),
        (
            "m5",
            "user",
            vec![json!({ "type": "text", "text": "执行后台任务" })],
        ),
        (
            "m6",
            "assistant",
            vec![
                json!({ "type": "text", "text": "任务已完成，结果如下。" }),
                json!({ "type": "tool", "tool": "bash", "callID": "call-bg", "state": { "status": "error", "input": { "command": "sleep 1" }, "output": "Tool execution interrupted", "error": { "message": "Tool execution interrupted" } } }),
            ],
        ),
        (
            "m-ign",
            "user",
            vec![json!({ "type": "text", "text": "ignored noise", "ignored": true })],
        ),
        (
            "m-syn",
            "user",
            vec![json!({ "type": "text", "text": "synthetic continuation", "synthetic": true })],
        ),
        (
            "m-omo",
            "user",
            vec![
                json!({ "type": "text", "text": "<!-- OMO_INTERNAL_INITIATOR -->\nTodo continuation" }),
            ],
        ),
        (
            "m10",
            "user",
            vec![
                json!({ "type": "text", "text": "attached file context", "synthetic": true }),
                json!({ "type": "text", "text": "派发子代理" }),
            ],
        ),
        (
            "m11",
            "assistant",
            vec![
                json!({ "type": "tool", "tool": "task", "callID": "call-alpha", "state": { "status": "running", "input": { "prompt": "audit alpha", "subagent_type": "alpha-agent" }, "metadata": { "sessionId": "child-alpha" } } }),
                json!({ "type": "tool", "tool": "task", "callID": "call-beta", "state": { "status": "running", "input": { "prompt": "audit beta", "subagent_type": "beta-agent" }, "metadata": { "sessionId": "child-beta" } } }),
            ],
        ),
        (
            "m12",
            "user",
            vec![
                json!({ "type": "text", "text": "<!-- OMO_INTERNAL_INITIATOR -->\nSubagent task completed for child-alpha: alpha report ready" }),
            ],
        ),
        (
            "m13",
            "assistant",
            vec![json!({ "type": "text", "text": "收到子代理汇报。" })],
        ),
    ] {
        conn.execute(
            "INSERT INTO message VALUES (?1, 'ses-omo', ?2)",
            [mid, &json!({ "role": role }).to_string()],
        )
        .unwrap();
        for (idx, part_val) in parts.iter().enumerate() {
            conn.execute(
                "INSERT INTO part VALUES (?1, ?2, 'ses-omo', ?3)",
                [
                    format!("{mid}-p{idx}"),
                    mid.to_string(),
                    part_val.to_string(),
                ],
            )
            .unwrap();
        }
    }
    drop(conn);

    let source = json!({ "kind": "sqlite", "location": db_path });
    let amb_res = run_driver(
        "read_session",
        source.clone(),
        json!({ "session_id": "ses-amb" }),
        vec![],
    )
    .await;
    let amb_parts = &amb_res.sessions[0].turns[0].parts;
    let ambient: Vec<_> = amb_parts
        .iter()
        .filter(|p| p.content_card.as_ref().map(|c| c.kind.as_str()) == Some("opencode.ambient"))
        .collect();
    assert_eq!(
        ambient.len(),
        2,
        "expected 2 ambient batches separated by failure"
    );
    assert_eq!(
        ambient[0].text.as_deref().unwrap(),
        "Read /tmp/project/src/a.ts#L1-25\nSearch \"auth\" @ /tmp/project/src\nSearch \"foo\" @ /tmp/project/src"
    );
    assert_eq!(meta_of(ambient[0])["batch_count"], 3);
    let failed = amb_parts
        .iter()
        .find(|p| p.source_execution_id.as_deref() == Some("oc-fail"))
        .expect("failed read part");
    assert_eq!(
        failed.content_card.as_ref().unwrap().kind,
        "opencode.result"
    );
    assert_eq!(failed.status.as_deref(), Some("error"));
    assert_eq!(failed.text.as_deref(), Some("ENOENT: missing"));
    assert_eq!(
        ambient[1].text.as_deref(),
        Some("Find *.rs @ /tmp/project/src")
    );

    let omo_res = run_driver(
        "read_session",
        source,
        json!({ "session_id": "ses-omo" }),
        vec![],
    )
    .await;
    let turns = &omo_res.sessions[0].turns;
    assert_eq!(
        turns.len(),
        4,
        "standalone OMO + 3 human turns; ignored/syn/OMO frames absorbed"
    );
    assert_eq!(turns[0].prompt_kind.as_deref(), Some("system"));
    assert!(turns[0].parts.iter().any(|p| p
        .text
        .as_deref()
        .unwrap_or("")
        .contains("Bootstrap answer")));

    let q_answer = turns[1]
        .parts
        .iter()
        .find(|p| p.text.as_deref().unwrap_or("").contains("配置已确认"))
        .unwrap();
    assert_eq!(meta_of(q_answer)["is_final_answer"], true);

    let int_turn = &turns[2];
    let int_answer = int_turn
        .parts
        .iter()
        .find(|p| p.text.as_deref().unwrap_or("").contains("任务已完成"))
        .unwrap();
    assert_eq!(meta_of(int_answer)["is_final_answer"], true);
    let absorbed_text: String = int_turn
        .parts
        .iter()
        .filter(|p| p.content_card.as_ref().map(|c| c.kind.as_str()) == Some("opencode.ambient"))
        .filter_map(|p| p.text.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(absorbed_text.contains("synthetic continuation"));
    assert!(absorbed_text.contains("Todo continuation"));
    assert!(!int_turn.parts.iter().any(|p| p
        .text
        .as_deref()
        .unwrap_or("")
        .contains("ignored noise")));

    let sub_turn = &turns[3];
    assert_eq!(sub_turn.prompt, "派发子代理");
    assert!(sub_turn.parts.iter().any(|p| {
        p.content_card.as_ref().map(|c| c.kind.as_str()) == Some("opencode.ambient")
            && p.text
                .as_deref()
                .unwrap_or("")
                .contains("attached file context")
    }));
    let subagents: Vec<_> = sub_turn
        .parts
        .iter()
        .filter(|p| p.kind == ConversationPartKind::Subagent)
        .collect();
    assert_eq!(subagents.len(), 2);
    assert_eq!(meta_of(subagents[0])["status"], "completed");
    assert!(meta_of(subagents[0])["report_summary"]
        .as_str()
        .unwrap()
        .contains("alpha report ready"));
    assert_eq!(meta_of(subagents[1])["status"], "running");
    assert!(
        sub_turn
            .parts
            .iter()
            .any(|p| p.text.as_deref().unwrap_or("").contains("收到子代理汇报。")),
        "assistant follow-up after absorbed OMO callback must be preserved"
    );
}

#[tokio::test]
async fn opencode_normalized_sqlite_dual_merge_and_version_drift_detection() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("opencode.db");
    let conn = create_sqlite_schema_db(&db_path);
    conn.execute_batch(
        r#"
        CREATE TABLE session (id TEXT, title TEXT, project TEXT, updated_at TEXT, parent_id TEXT);
        CREATE TABLE message (id TEXT, session_id TEXT, data TEXT);
        CREATE TABLE part (id TEXT, message_id TEXT, session_id TEXT, time_updated INTEGER, data TEXT);
        "#,
    )
    .unwrap();

    let created_ms: i64 = 1_797_298_200_000;
    let completed_ms: i64 = created_ms + 407_442;
    conn.execute(
        "INSERT INTO session_v2 VALUES ('ses_sqlite_only', 'p1', NULL, 'SQLite Schema', '/tmp/s2', ?1, ?2)",
        rusqlite::params![created_ms, completed_ms],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_message VALUES ('m-u1', 'ses_sqlite_only', 'user', 1, ?1, ?1, ?2)",
        rusqlite::params![
            created_ms,
            json!({ "time": { "created": created_ms }, "text": "更新入口并确认" }).to_string()
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_message VALUES ('m-a1', 'ses_sqlite_only', 'assistant', 2, ?1, ?2, ?3)",
        rusqlite::params![
            created_ms + 1000,
            completed_ms,
            json!({
                "time": { "created": created_ms + 1000, "completed": completed_ms },
                "model": { "id": "deepseek-v4.1-flash-free", "providerID": "opencode" },
                "tokens": { "input": 120, "output": 45, "reasoning": 10, "cache": { "read": 300, "write": 0 } },
                "content": []
            }).to_string()
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_part VALUES ('m-a1', 'ses_sqlite_only', 0, 'reasoning', NULL, ?1, ?1, ?2)",
        rusqlite::params![created_ms + 1100, json!({ "type": "reasoning", "text": "hidden" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_part VALUES ('m-a1', 'ses_sqlite_only', 1, 'tool', 'call-read', ?1, ?1, ?2)",
        rusqlite::params![created_ms + 1200, json!({ "type": "tool", "id": "call-read", "name": "read", "state": { "status": "completed", "input": { "path": "/tmp/s2/src/index.ts", "limit": 50 }, "content": [{ "type": "text", "text": "ok" }] } }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_part VALUES ('m-a1', 'ses_sqlite_only', 2, 'tool', 'call-edit', ?1, ?1, ?2)",
        rusqlite::params![created_ms + 1300, json!({
            "type": "tool", "id": "call-edit", "name": "edit",
            "state": {
                "status": "completed",
                "input": { "path": "/tmp/s2/src/index.ts", "oldString": "1", "newString": "2" },
                "metadata": { "files": [{ "file": "src/index.ts", "status": "modified", "patch": "Index: src/index.ts\n===================================================================\n--- src/index.ts\n+++ src/index.ts\n@@ -1 +1 @@\n-console.log(1);\n+console.log(2);\n" }] }
            }
        }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_part VALUES ('m-a1', 'ses_sqlite_only', 3, 'text', NULL, ?1, ?1, ?2)",
        rusqlite::params![
            created_ms + 1400,
            json!({ "type": "text", "text": "已更新，请确认。" }).to_string()
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_part VALUES ('m-a1', 'ses_sqlite_only', 4, 'tool', 'call-q', ?1, ?1, ?2)",
        rusqlite::params![created_ms + 1500, json!({ "type": "tool", "id": "call-q", "name": "ask_question", "state": { "status": "pending", "input": { "questions": [] } } }).to_string()],
    )
    .unwrap();

    // Mixed dual-table row where legacy JSON has richer parts than empty normalized SQLite row.
    conn.execute(
        "INSERT INTO session VALUES ('ses-both', 'Both', '/tmp/s1', '2026-12-10T00:00:00Z', NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mb-u', 'ses-both', ?1)",
        [json!({ "role": "user" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pb-u', 'mb-u', 'ses-both', 100, ?1)",
        [json!({ "type": "text", "text": "dual q" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mb-a', 'ses-both', ?1)",
        [json!({ "role": "assistant" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pb-a', 'mb-a', 'ses-both', 200, ?1)",
        [json!({ "type": "text", "text": "legacy rich answer" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pb-extra', 'mb-a', 'ses-both', 250, ?1)",
        [json!({ "type": "text", "text": "extra part" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_v2 VALUES ('ses-both', 'p1', NULL, 'Both', '/tmp/s1', ?1, ?1)",
        [Date::from_str_ms("2026-12-10T00:00:00Z")],
    )
    .unwrap();
    drop(conn);

    let source = json!({ "kind": "sqlite", "location": db_path });
    let list_before = run_driver("list_sessions", source.clone(), json!({}), vec![]).await;
    assert_eq!(list_before.session_descriptors.len(), 2);
    let both_tok_before = list_before
        .session_descriptors
        .iter()
        .find(|d| d.external_id == "ses-both")
        .unwrap()
        .version_token
        .clone();

    let s2_res = run_driver(
        "read_session",
        source.clone(),
        json!({ "session_id": "ses_sqlite_only" }),
        vec![],
    )
    .await;
    let s2 = &s2_res.sessions[0];
    assert!(s2.started_at.as_deref().unwrap().ends_with('Z'));
    assert!(s2.updated_at.as_deref().unwrap().ends_with('Z'));
    assert_eq!(
        s2.turns[0].model.as_deref(),
        Some("deepseek-v4.1-flash-free")
    );
    assert_eq!(s2.turns[0].usage.as_ref().unwrap().input_tokens, 120);
    assert!(s2.turns[0]
        .parts
        .iter()
        .any(|p| p.kind == ConversationPartKind::FileChange
            && p.text
                .as_deref()
                .unwrap_or("")
                .contains("diff --git a/src/index.ts")));
    let s2_answer = s2.turns[0]
        .parts
        .iter()
        .find(|p| p.text.as_deref().unwrap_or("").contains("已更新"))
        .unwrap();
    assert_eq!(meta_of(s2_answer)["is_final_answer"], true);

    let both_res = run_driver(
        "read_session",
        source.clone(),
        json!({ "session_id": "ses-both" }),
        vec![],
    )
    .await;
    assert!(both_res.sessions[0].turns[0].parts.iter().any(|p| p
        .text
        .as_deref()
        .unwrap_or("")
        .contains("legacy rich answer")));

    // Non-tail part deletion in legacy table must change version_token.
    let conn = Connection::open(&db_path).unwrap();
    conn.execute("DELETE FROM part WHERE id = 'pb-a'", [])
        .unwrap();
    drop(conn);
    let list_after = run_driver("list_sessions", source, json!({}), vec![]).await;
    let both_tok_after = list_after
        .session_descriptors
        .iter()
        .find(|d| d.external_id == "ses-both")
        .unwrap()
        .version_token
        .clone();
    assert_ne!(
        both_tok_before, both_tok_after,
        "non-tail part deletion must bump version_token"
    );
}

struct Date;
impl Date {
    fn from_str_ms(iso: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(iso)
            .unwrap()
            .timestamp_millis()
    }
}

#[tokio::test]
async fn opencode_t3code_wrapper_claims_stitches_remaps_children_and_persists() {
    let sandbox = TempDir::new().unwrap();
    let state_root = sandbox.path().join(".t3/userdata");
    let acc_a = sandbox.path().join("accounts/a");
    let acc_b = sandbox.path().join("accounts/b");
    let repo = sandbox.path().join("repos/oc-t3");
    fs::create_dir_all(&state_root).unwrap();
    fs::create_dir_all(acc_a.join("opencode")).unwrap();
    fs::create_dir_all(acc_b.join("opencode")).unwrap();
    fs::create_dir_all(&repo).unwrap();

    fs::write(
        state_root.join("settings.json"),
        serde_json::to_string_pretty(&json!({
            "providerInstances": {
                "opencode_a": {
                    "driver": "opencode",
                    "enabled": true,
                    "environment": [
                        { "name": "XDG_DATA_HOME", "value": acc_a },
                        { "name": "OPENCODE_DB", "value": "custom.db" }
                    ]
                },
                "opencode_b": {
                    "driver": "opencode",
                    "enabled": true,
                    "environment": [
                        { "name": "OPENCODE_DATA_DIR", "value": acc_b.to_string_lossy() }
                    ]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let native_seg1 = "ses_1aa000000000000SegOne01";
    let native_seg2 = "ses_2bb000000000000SegTwo02";
    let native_child = "ses_2bb000000000000Child001";
    let native_deleted = "ses_3cc000000000000Deleted1";
    let native_import_base = "ses_4dd000000000000ImpBase1";
    let native_import_cont = "ses_5ee000000000000ImpCont1";
    let native_free = "ses_6ff000000000000Native01";

    let tid_stitch = "11111111-aaaa-4aaa-8aaa-111111111111";
    let tid_deleted = "22222222-bbbb-4bbb-8bbb-222222222222";
    let tid_import = format!("import:opencode:{native_import_base}");
    let tid_mirror = "thread:subagent:mirror01";

    let t3_db_path = state_root.join("statev2.sqlite");
    let t3 = create_t3_db(&t3_db_path);
    insert_t3_thread(
        &t3,
        tid_stitch,
        "Stitched OC Thread",
        "opencode_a",
        repo.to_str().unwrap(),
        None,
        json!({}),
    );
    insert_t3_opencode_binding(
        &t3,
        tid_stitch,
        "opencode_a",
        native_seg1,
        1,
        Some("node-1"),
        Some(&format!("run:thread:{tid_stitch}:ordinal:1")),
    );
    insert_t3_opencode_binding(
        &t3,
        tid_stitch,
        "opencode_b",
        native_seg2,
        2,
        Some("node-2"),
        Some(&format!("run:thread:{tid_stitch}:ordinal:2")),
    );
    insert_t3_user_message(&t3, "um-1", tid_stitch, 1, "node-1", "Clean prompt 1");
    insert_t3_user_message(&t3, "um-2", tid_stitch, 2, "node-2", "Clean prompt 2");

    insert_t3_thread(
        &t3,
        tid_deleted,
        "Deleted OC Thread",
        "opencode_a",
        repo.to_str().unwrap(),
        Some("2026-11-25T03:00:00Z"),
        json!({}),
    );
    insert_t3_opencode_binding(
        &t3,
        tid_deleted,
        "opencode_a",
        native_deleted,
        1,
        None,
        None,
    );

    insert_t3_thread(
        &t3,
        &tid_import,
        "Imported Thread",
        "opencode_a",
        repo.to_str().unwrap(),
        None,
        json!({ "creationSource": "server", "historyOrigin": "v1_import" }),
    );
    insert_t3_opencode_binding(
        &t3,
        &tid_import,
        "opencode_a",
        native_import_base,
        1,
        None,
        None,
    );
    insert_t3_opencode_binding(
        &t3,
        &tid_import,
        "opencode_b",
        native_import_cont,
        2,
        None,
        None,
    );

    insert_t3_thread(
        &t3,
        tid_mirror,
        "Mirror Row",
        "opencode_a",
        repo.to_str().unwrap(),
        None,
        json!({ "creationSource": "provider", "lineage": { "relationshipToParent": "subagent", "parentThreadId": tid_stitch } }),
    );
    insert_t3_opencode_binding(&t3, tid_mirror, "opencode_a", native_free, 1, None, None);
    drop(t3);

    // Account A uses OPENCODE_DB=custom.db.
    let db_a = acc_a.join("opencode/custom.db");
    let ca = create_legacy_db(&db_a);
    for (sid, text) in [
        (native_seg1, "<t3_code_instructions>noise</t3_code_instructions><user_request>Wrapped seg1</user_request>"),
        (native_deleted, "Deleted native"),
        (native_import_base, "Original imported native"),
        (native_free, "Free native"),
    ] {
        ca.execute("INSERT INTO session VALUES (?1, ?1, ?2, '2026-11-25T01:00:00Z', NULL)", [sid, repo.to_str().unwrap()]).unwrap();
        ca.execute("INSERT INTO message VALUES (?1, ?2, ?3)", [format!("{sid}-u"), sid.to_string(), json!({ "role": "user", "time": { "created": "2026-11-25T01:00:00Z" } }).to_string()]).unwrap();
        ca.execute("INSERT INTO part VALUES (?1, ?2, ?3, ?4)", [format!("{sid}-pu"), format!("{sid}-u"), sid.to_string(), json!({ "type": "text", "text": text }).to_string()]).unwrap();
        ca.execute("INSERT INTO message VALUES (?1, ?2, ?3)", [format!("{sid}-a"), sid.to_string(), json!({ "role": "assistant", "time": { "created": "2026-11-25T01:00:10Z" } }).to_string()]).unwrap();
        ca.execute("INSERT INTO part VALUES (?1, ?2, ?3, ?4)", [format!("{sid}-pa"), format!("{sid}-a"), sid.to_string(), json!({ "type": "text", "text": format!("reply {sid}") }).to_string()]).unwrap();
    }
    drop(ca);

    // Account B uses default opencode.db with normalized SQLite tables + a child session.
    let db_b = acc_b.join("opencode/opencode.db");
    let cb = create_sqlite_schema_db(&db_b);
    let t0 = Date::from_str_ms("2026-11-25T01:01:00Z");
    cb.execute(
        "INSERT INTO session_v2 VALUES (?1, 'p', NULL, 'Seg2', ?2, ?3, ?4)",
        rusqlite::params![native_seg2, repo.to_str().unwrap(), t0, t0 + 10_000],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_message VALUES ('s2-u', ?1, 'user', 1, ?2, ?2, ?3)",
        rusqlite::params![
            native_seg2,
            t0,
            json!({ "text": "Wrapped seg2" }).to_string()
        ],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_message VALUES ('s2-a', ?1, 'assistant', 2, ?2, ?3, ?4)",
        rusqlite::params![
            native_seg2,
            t0 + 1000,
            t0 + 5000,
            json!({ "content": [] }).to_string()
        ],
    )
    .unwrap();
    cb.execute("INSERT INTO session_part VALUES ('s2-a', ?1, 0, 'tool', 'call-c1', ?2, ?2, ?3)", rusqlite::params![native_seg2, t0 + 1500, json!({ "type": "tool", "name": "task", "state": { "status": "completed", "input": { "prompt": "audit", "subagent_type": "reviewer" }, "metadata": { "sessionId": native_child }, "output": "done" } }).to_string()]).unwrap();
    cb.execute(
        "INSERT INTO session_part VALUES ('s2-a', ?1, 1, 'text', NULL, ?2, ?2, ?3)",
        rusqlite::params![
            native_seg2,
            t0 + 2000,
            json!({ "type": "text", "text": "seg2 reply" }).to_string()
        ],
    )
    .unwrap();

    cb.execute("INSERT INTO session_v2 VALUES (?1, 'p', ?2, 'Child Task (@reviewer subagent)', ?3, ?4, ?5)", rusqlite::params![native_child, native_seg2, repo.to_str().unwrap(), t0 + 1600, t0 + 1800]).unwrap();
    cb.execute(
        "INSERT INTO session_message VALUES ('c1-u', ?1, 'user', 1, ?2, ?2, ?3)",
        rusqlite::params![
            native_child,
            t0 + 1600,
            json!({ "text": "child audit" }).to_string()
        ],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_message VALUES ('c1-a', ?1, 'assistant', 2, ?2, ?3, ?4)",
        rusqlite::params![
            native_child,
            t0 + 1700,
            t0 + 1800,
            json!({ "content": [] }).to_string()
        ],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_part VALUES ('c1-a', ?1, 0, 'text', NULL, ?2, ?2, ?3)",
        rusqlite::params![
            native_child,
            t0 + 1700,
            json!({ "type": "text", "text": "child ok" }).to_string()
        ],
    )
    .unwrap();

    cb.execute(
        "INSERT INTO session_v2 VALUES (?1, 'p', NULL, 'Import Cont', ?2, ?3, ?4)",
        rusqlite::params![native_import_cont, repo.to_str().unwrap(), t0, t0 + 1000],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_message VALUES ('ic-u', ?1, 'user', 1, ?2, ?2, ?3)",
        rusqlite::params![
            native_import_cont,
            t0,
            json!({ "text": "continuation prompt" }).to_string()
        ],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_message VALUES ('ic-a', ?1, 'assistant', 2, ?2, ?3, ?4)",
        rusqlite::params![
            native_import_cont,
            t0 + 500,
            t0 + 1000,
            json!({ "content": [] }).to_string()
        ],
    )
    .unwrap();
    cb.execute(
        "INSERT INTO session_part VALUES ('ic-a', ?1, 0, 'text', NULL, ?2, ?2, ?3)",
        rusqlite::params![
            native_import_cont,
            t0 + 500,
            json!({ "type": "text", "text": "continuation reply" }).to_string()
        ],
    )
    .unwrap();
    drop(cb);

    let source = json!({
        "kind": "sqlite",
        "location": t3_db_path,
        "config": {
            "t3code_home": state_root,
            "opencode_data_dbs": [db_a, db_b]
        }
    });
    let wrapped_list = run_wrapped(
        "list_sessions",
        source.clone(),
        json!({}),
        vec![sandbox.path().to_path_buf()],
    )
    .await;
    assert_eq!(wrapped_list.active_wrapper_ids, vec!["t3code"]);
    assert!(wrapped_list.claimed_native_ids.contains(native_seg1));
    assert!(wrapped_list.claimed_native_ids.contains(native_seg2));
    assert!(wrapped_list.claimed_native_ids.contains(native_deleted));
    assert!(wrapped_list.claimed_native_ids.contains(native_import_cont));
    assert!(
        !wrapped_list.claimed_native_ids.contains(native_import_base),
        "import base must stay native"
    );
    assert!(
        !wrapped_list.claimed_native_ids.contains(native_free),
        "mirror row must not claim native"
    );

    let desc_ids: Vec<_> = wrapped_list
        .run_result
        .session_descriptors
        .iter()
        .map(|d| d.external_id.as_str())
        .collect();
    assert!(desc_ids.contains(&format!("t3code:{tid_stitch}").as_str()));
    assert!(desc_ids.contains(&format!("t3code:{tid_import}").as_str()));
    assert!(!desc_ids.contains(&format!("t3code:{tid_deleted}").as_str()));
    assert!(!desc_ids.contains(&format!("t3code:{tid_mirror}").as_str()));

    let wrapped_read = run_wrapped(
        "read_session",
        source,
        json!({ "session_id": format!("t3code:{tid_stitch}") }),
        vec![sandbox.path().to_path_buf()],
    )
    .await;
    for attr in &wrapped_read.attributed_sessions {
        assert_eq!(
            attr.adapter_id, "opencode",
            "ADE wrapper must never hijack adapter_id"
        );
    }
    let main_id = format!("t3code:{tid_stitch}");
    let main: &NormalizedConversationSession = wrapped_read
        .run_result
        .sessions
        .iter()
        .find(|s| s.external_id == main_id)
        .expect("stitched main session");
    assert_eq!(main.turns.len(), 2);
    assert_eq!(main.turns[0].prompt, "Clean prompt 1");
    assert_eq!(main.turns[1].prompt, "Clean prompt 2");

    let remapped_child_id = format!("{main_id}:subagent:{native_child}");
    let child = wrapped_read
        .run_result
        .sessions
        .iter()
        .find(|s| s.external_id == remapped_child_id)
        .expect("remapped child session");
    assert_eq!(child.user_visible, Some(false));
    let child_purpose: Value =
        serde_json::from_str(child.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(child_purpose["parent_external_id"], main_id);
    assert_eq!(child_purpose["parent_turn_index"], 1);
    let anchor = main.turns[1]
        .parts
        .iter()
        .find(|p| p.kind == ConversationPartKind::Subagent)
        .expect("anchor");
    assert_eq!(meta_of(anchor)["child_external_id"], remapped_child_id);

    // Custom OpenCode directory must never probe T3.
    let custom_dir = sandbox.path().join("custom-oc");
    fs::create_dir_all(&custom_dir).unwrap();
    let custom_db = custom_dir.join("opencode.db");
    let cc = create_legacy_db(&custom_db);
    cc.execute(
        "INSERT INTO session VALUES ('ses-custom', 'Custom', ?1, '2026-11-25T01:00:00Z', NULL)",
        [repo.to_str().unwrap()],
    )
    .unwrap();
    cc.execute(
        "INSERT INTO message VALUES ('mc-u', 'ses-custom', ?1)",
        [json!({ "role": "user" }).to_string()],
    )
    .unwrap();
    cc.execute(
        "INSERT INTO part VALUES ('pc-u', 'mc-u', 'ses-custom', ?1)",
        [json!({ "type": "text", "text": "custom prompt" }).to_string()],
    )
    .unwrap();
    cc.execute(
        "INSERT INTO message VALUES ('mc-a', 'ses-custom', ?1)",
        [json!({ "role": "assistant" }).to_string()],
    )
    .unwrap();
    cc.execute(
        "INSERT INTO part VALUES ('pc-a', 'mc-a', 'ses-custom', ?1)",
        [json!({ "type": "text", "text": "custom ok" }).to_string()],
    )
    .unwrap();
    drop(cc);
    let custom_list = run_driver(
        "list_sessions",
        json!({ "kind": "directory", "location": custom_dir }),
        json!({}),
        vec![],
    )
    .await;
    assert_eq!(
        custom_list
            .session_descriptors
            .iter()
            .map(|d| d.external_id.as_str())
            .collect::<Vec<_>>(),
        vec!["ses-custom"]
    );

    // Persist wrapped T3 + OpenCode session into migrated SQLite and read back cleanly.
    let pkg = validate_conversation_adapter_package_dir(&opencode_driver_dir()).unwrap();
    let mv = &pkg.adapter_validation;
    let now = Utc::now().to_rfc3339();
    let adapter = ConversationAdapter {
        id: "opencode".to_string(),
        name: "OpenCode".to_string(),
        kind: ConversationAdapterKind::External,
        version: mv.manifest.version.clone(),
        enabled: true,
        manifest_path: Some(mv.manifest_path.clone()),
        executable_path: Some(mv.executable_path.clone()),
        content_hash: Some(mv.content_hash.clone()),
        trusted_hash: Some(mv.content_hash.clone()),
        trust_state: ConversationAdapterTrustState::BuiltIn,
        protocol_version: Some(1),
        capabilities: mv.manifest.capabilities.clone(),
        input_kinds: mv.manifest.input_kinds.clone(),
        card_contract_version: mv.manifest.card_contract_version,
        card_kinds: mv.manifest.card_kinds.clone(),
        projection_version: mv.manifest.projection_version,
        app_kind: mv.manifest.app_kind.clone(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let stream = ConversationStream {
        id: "stream-opencode-t3-e2e".to_string(),
        adapter_id: "opencode".to_string(),
        name: "OpenCode T3 E2E".to_string(),
        kind: ConversationSourceKind::Sqlite,
        location: t3_db_path.to_string_lossy().to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    };
    let test_db = TempTestDb::new("opencode-t3-e2e");
    let pool = open_migrated_pool(&test_db.path).await.unwrap();
    upsert_conversation_adapter_sqlx(&pool, &adapter)
        .await
        .unwrap();
    upsert_conversation_stream_sqlx(&pool, &stream)
        .await
        .unwrap();
    let imported =
        import_conversation_sessions_sqlx(&pool, &stream, &wrapped_read.run_result.sessions, false)
            .await
            .unwrap();
    assert_eq!(imported.session_count, 2);

    let sessions = conversations::list_recent_conversation_sessions_sqlx(
        &pool,
        "1970-01-01T00:00:00Z",
        "2100-01-01T00:00:00Z",
        "/__none__",
    )
    .await
    .unwrap();
    assert_eq!(
        sessions.len(),
        1,
        "only main visible session in recent list"
    );
    let detail = load_conversation_session_detail_sqlx(&pool, &sessions[0].session.session.id)
        .await
        .unwrap();
    assert_eq!(detail.session.adapter_id, "opencode");
    assert_eq!(detail.turns.len(), 2);
}

#[tokio::test]
async fn opencode_embedded_driver_produces_golden_output() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("opencode.db");
    let conn = create_legacy_db(&db_path);
    conn.execute("INSERT INTO session VALUES ('ses-golden', 'Golden Check', '/tmp/project', '2026-08-06T00:00:10Z', NULL)", []).unwrap();
    conn.execute("INSERT INTO message VALUES ('mg-u', 'ses-golden', ?1)", [json!({
        "role": "user",
        "time": { "created": "2026-08-06T00:00:00Z" },
        "summary": { "diffs": [{ "file": "src/app.ts", "status": "modified", "patch": "@@ -1 +1 @@\n-a\n+b" }] }
    }).to_string()]).unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pg-u', 'mg-u', 'ses-golden', ?1)",
        [json!({ "type": "text", "text": "优化入口" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO message VALUES ('mg-a', 'ses-golden', ?1)",
        [json!({
            "role": "assistant",
            "modelID": "glm-4.6",
            "tokens": { "input": 88, "output": 12 },
            "time": { "created": "2026-08-06T00:00:05Z" }
        })
        .to_string()],
    )
    .unwrap();
    conn.execute("INSERT INTO part VALUES ('pg-a1', 'mg-a', 'ses-golden', ?1)", [json!({ "type": "tool", "tool": "read", "callID": "g-r1", "state": { "status": "completed", "input": { "filePath": "/tmp/project/src/app.ts", "offset": 1, "limit": 20 }, "output": "a" } }).to_string()]).unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pg-a2', 'mg-a', 'ses-golden', ?1)",
        [json!({ "type": "patch", "hash": "h1", "files": ["src/app.ts"] }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES ('pg-a3', 'mg-a', 'ses-golden', ?1)",
        [json!({ "type": "text", "text": "已完成优化。" }).to_string()],
    )
    .unwrap();
    drop(conn);

    // Embedded JS output verified directly against golden expectations (legacy Node adapter retired in T09).
    let embedded = run_driver(
        "read_session",
        json!({ "kind": "sqlite", "location": db_path }),
        json!({ "session_id": "ses-golden" }),
        vec![],
    )
    .await;
    let emb_s = &embedded.sessions[0];

    assert_eq!(emb_s.external_id, "ses-golden");
    assert_eq!(emb_s.title.as_deref(), Some("Golden Check"));
    assert_eq!(emb_s.turns.len(), 1);
    assert_eq!(emb_s.turns[0].prompt, "优化入口");
    assert_eq!(emb_s.turns[0].model.as_deref(), Some("glm-4.6"));
    assert_eq!(
        emb_s.turns[0].usage.as_ref().unwrap().input_tokens as u64,
        88
    );
    assert_eq!(
        emb_s.turns[0].usage.as_ref().unwrap().output_tokens as u64,
        12
    );
    let emb_kinds: Vec<&str> = emb_s.turns[0]
        .parts
        .iter()
        .map(|p| {
            p.content_card
                .as_ref()
                .map(|c| c.kind.as_str())
                .unwrap_or("")
        })
        .collect();
    assert!(
        emb_kinds.contains(&"opencode.file-change"),
        "expected opencode.file-change card in golden output, got {emb_kinds:?}"
    );
    assert!(
        emb_s.turns[0]
            .parts
            .iter()
            .any(|p| p.text.as_deref() == Some("已完成优化。")),
        "expected final answer text in golden output"
    );
}
