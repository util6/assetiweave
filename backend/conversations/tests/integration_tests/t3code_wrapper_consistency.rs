//! Integration tests for the unified `builtin-assets/adapters/wrappers/t3code/` ADE wrapper,
//! asserting every semantic contract from `scripts/conversation-adapter-t3code-consistency.test.mjs`
//! on the single embedded QuickJS engine.

use conversations::{
    materialize_cleaning_runtime_scripts_at, run_wrapped_embedded_js, ActiveWrapperPackage,
    ConversationAdapterManifest, WrappedDriverRequest,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

const BODY_SENTINEL: &str = "CROSS_ADAPTER_UNRELATED_BODY_MUST_NEVER_ESCAPE";

fn t3code_wrapper_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/wrappers/t3code")
}

fn load_t3code_wrapper() -> ActiveWrapperPackage {
    let dir = t3code_wrapper_dir();
    let text = fs::read_to_string(dir.join("conversation-adapter.json")).expect("read manifest");
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&text).expect("parse t3code manifest");
    ActiveWrapperPackage {
        manifest,
        manifest_dir: dir,
        entry: "wrapper.mjs".to_string(),
    }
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

fn insert_thread(
    conn: &Connection,
    thread_id: &str,
    title: &str,
    deleted_at: Option<&str>,
    payload_extra: Value,
) {
    let mut payload = json!({
        "id": thread_id,
        "title": title,
        "deletedAt": deleted_at,
        "providerInstanceId": "codex",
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
           VALUES (?1, 'proj-1', ?2, 'codex', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', ?3, ?4, 'codex', '/repos/demo-app')"#,
        rusqlite::params![thread_id, title, deleted_at, payload.to_string()],
    )
    .unwrap();
}

fn insert_binding(conn: &Connection, thread_id: &str, native_id: &str, ordinal: i64) {
    let pt_id =
        format!("provider-thread:provider:codex:provider-instance:codex:native-thread:{native_id}");
    let pt_payload = json!({
        "id": pt_id,
        "driver": "codex",
        "providerInstanceId": "codex",
        "nativeThreadRef": { "driver": "codex", "nativeId": native_id }
    });
    conn.execute(
        r#"INSERT OR IGNORE INTO orchestration_v2_projection_provider_threads
           (provider_thread_id, thread_id, provider, updated_at, payload_json, driver, provider_instance_id)
           VALUES (?1, ?2, 'codex', '2026-11-25T02:00:00Z', ?3, 'codex', 'codex')"#,
        rusqlite::params![pt_id, thread_id, pt_payload.to_string()],
    )
    .unwrap();
    let run_id = format!("run:thread:{thread_id}:ordinal:{ordinal}");
    let node_id = format!("node:run:run%3Athread%3A{thread_id}%3Aordinal%3A{ordinal}:root");
    let turn_id = format!("provider-turn:provider:codex:native-turn:{native_id}:turn:{ordinal}");
    let turn_payload = json!({
        "nativeTurnRef": { "driver": "codex", "nativeId": format!("{native_id}:turn:{ordinal}") },
        "runId": run_id,
        "nodeId": node_id
    });
    conn.execute(
        r#"INSERT INTO orchestration_v2_projection_provider_turns
           (provider_turn_id, thread_id, provider_thread_id, node_id, ordinal, status, started_at, completed_at, payload_json)
           VALUES (?1, ?2, ?3, ?4, ?5, 'completed', '2026-11-25T01:00:00Z', '2026-11-25T01:00:30Z', ?6)"#,
        rusqlite::params![turn_id, thread_id, pt_id, node_id, ordinal, turn_payload.to_string()],
    )
    .unwrap();
}

fn insert_user_message(conn: &Connection, thread_id: &str, ordinal: i64, text: &str) {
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

fn write_stub_codex_driver(dir: &Path) -> ConversationAdapterManifest {
    fs::create_dir_all(dir).unwrap();
    let manifest_json = json!({
        "schema_version": 1,
        "id": "codex",
        "name": "Codex Stub",
        "version": "0.1.0",
        "protocol_version": 1,
        "kind": "driver",
        "raw_session_schema": 1,
        "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["sqlite", "directory"],
        "card_contract_version": 1,
        "card_kinds": []
    });
    fs::write(
        dir.join("conversation-adapter.json"),
        serde_json::to_string_pretty(&manifest_json).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("driver.mjs"),
        r#"
const SESSIONS = {
  "nat-seg1": {
    root: {
      external_id: "nat-seg1",
      project_path: "/repos/demo-app",
      source_fingerprint: "fp-seg1",
      turns: [{
        external_id: "t1",
        turn_index: 0,
        started_at: "2026-11-25T01:00:00Z",
        user_text: "<t3_code_instructions>noise</t3_code_instructions><user_request>Raw seg1</user_request>",
        parts: [
          { role: "assistant", kind: "text", text: "seg1 reply" },
          { role: "assistant", kind: "subagent", text: "spawned", metadata_json: JSON.stringify({ child_external_id: "nat-sub" }) }
        ]
      }]
    },
    children: [{
      external_id: "nat-sub",
      user_visible: false,
      execution_origin: "subagent",
      execution_purpose: JSON.stringify({ kind: "subagent", parent_external_id: "nat-seg1" }),
      source_fingerprint: "fp-sub",
      turns: [{
        external_id: "ct1",
        turn_index: 0,
        user_text: "inspect child",
        parts: [{ role: "assistant", kind: "text", text: "child done" }]
      }]
    }]
  },
  "nat-seg2": {
    root: {
      external_id: "nat-seg2",
      project_path: "/repos/demo-app",
      source_fingerprint: "fp-seg2",
      turns: [{
        external_id: "t1",
        turn_index: 0,
        started_at: "2026-11-25T01:01:00Z",
        user_text: "Raw seg2",
        parts: [{ role: "assistant", kind: "text", text: "seg2 reply" }]
      }]
    },
    children: []
  },
  "nat-delegate": {
    root: {
      external_id: "nat-delegate",
      project_path: "/repos/demo-app",
      source_fingerprint: "fp-del",
      turns: [{
        external_id: "t1",
        turn_index: 0,
        started_at: "2026-11-25T01:00:00Z",
        user_text: "Raw delegate",
        parts: [{ role: "assistant", kind: "text", text: "del ok" }]
      }]
    },
    children: []
  },
  "nat-import": {
    root: {
      external_id: "nat-import",
      project_path: "/repos/demo-app",
      source_fingerprint: "fp-imp",
      turns: [{
        external_id: "t1",
        turn_index: 0,
        started_at: "2026-11-25T01:00:00Z",
        user_text: "Raw imported",
        parts: [{ role: "assistant", kind: "text", text: "imp ok" }]
      }]
    },
    children: []
  },
  "nat-fork": {
    root: {
      external_id: "nat-fork",
      project_path: "/repos/demo-app",
      source_fingerprint: "fp-fork",
      turns: [{
        external_id: "t1",
        turn_index: 0,
        started_at: "2026-11-25T01:00:00Z",
        user_text: "Raw fork",
        parts: [{ role: "assistant", kind: "text", text: "fork ok" }]
      }]
    },
    children: []
  }
};

export function readNativeSession(_host, ref) {
  return SESSIONS[ref.nativeSessionId] || null;
}

export function listSessions(_host, _source, ctx) {
  const claimed = new Set(ctx?.claimed_native_ids || []);
  const descriptors = [];
  for (const [id, entry] of Object.entries(SESSIONS)) {
    if (claimed.has(id)) continue;
    descriptors.push({
      external_id: id,
      updated_at: "2026-11-25T02:00:00Z",
      version_token: entry.root.source_fingerprint
    });
  }
  return { descriptors, snapshot_complete: true };
}

export function readSession(_host, _source, params) {
  const claimed = new Set(params?.claimed_native_ids || []);
  const sessions = [];
  for (const [id, entry] of Object.entries(SESSIONS)) {
    if (claimed.has(id)) continue;
    sessions.push(JSON.parse(JSON.stringify(entry.root)));
  }
  return { sessions };
}
"#,
    )
    .unwrap();
    serde_json::from_value(manifest_json).unwrap()
}

#[tokio::test]
async fn t3code_wrapper_enforces_all_cross_adapter_consistency_invariants() {
    let temp = TempDir::new().unwrap();
    let cleaning_dir = temp.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let driver_dir = temp.path().join("drivers/codex");
    let driver_manifest = write_stub_codex_driver(&driver_dir);
    let state_root = temp.path().join(".t3/userdata");
    fs::create_dir_all(&state_root).unwrap();
    let db_path = state_root.join("statev2.sqlite");

    {
        let conn = create_t3_db(&db_path);
        conn.execute(
            "INSERT INTO projection_projects VALUES ('proj-1', 'demo-app', '/repos/demo-app', '[]', '2026-11-25T01:00:00Z', '2026-11-25T02:00:00Z', NULL)",
            [],
        )
        .unwrap();

        // Normal multi-segment thread (seg1 + seg2)
        insert_thread(&conn, "tid-normal", "Normal thread", None, json!({}));
        insert_binding(&conn, "tid-normal", "nat-seg1", 1);
        insert_binding(&conn, "tid-normal", "nat-seg2", 2);
        insert_user_message(&conn, "tid-normal", 1, "Clean stitched prompt");

        // Deleted thread (must NOT appear in list/read, but nat-deleted is claimed)
        insert_thread(
            &conn,
            "tid-deleted",
            "Deleted thread",
            Some("2026-11-25T03:00:00Z"),
            json!({}),
        );
        insert_binding(&conn, "tid-deleted", "nat-deleted", 1);

        // Import thread: importBase ("nat-import") MUST remain unclaimed & native
        insert_thread(
            &conn,
            "import:codex:nat-import",
            "Imported history",
            None,
            json!({ "createdBy": "system", "creationSource": "server", "historyOrigin": "v1_import" }),
        );
        insert_binding(&conn, "import:codex:nat-import", "nat-import", 1);

        // Mirror row (thread:subagent:*) must NOT emit top-level descriptor
        insert_thread(
            &conn,
            "thread:subagent:mirror1",
            "Mirror subagent",
            None,
            json!({
                "createdBy": "agent",
                "creationSource": "provider",
                "lineage": { "relationshipToParent": "subagent", "parentThreadId": "tid-normal" }
            }),
        );
        insert_binding(&conn, "thread:subagent:mirror1", "nat-mirror", 1);

        // Delegated thread: must emit exact 8-key delegate_task purpose
        insert_thread(
            &conn,
            "tid-delegate",
            "Delegated worker",
            None,
            json!({
                "createdBy": "agent",
                "creationSource": "web",
                "lineage": {
                    "relationshipToParent": "subagent",
                    "parentThreadId": "tid-normal",
                    "delegatedFrom": "agent:orchestrator"
                }
            }),
        );
        insert_binding(&conn, "tid-delegate", "nat-delegate", 1);
        insert_user_message(&conn, "tid-delegate", 1, "Delegated prompt");

        // User fork thread: MUST emit execution_purpose = null (never delegate_task)
        insert_thread(
            &conn,
            "tid-fork",
            "Forked branch",
            None,
            json!({
                "createdBy": "user",
                "creationSource": "mobile",
                "lineage": {
                    "relationshipToParent": "fork",
                    "parentThreadId": "tid-normal"
                }
            }),
        );
        insert_binding(&conn, "tid-fork", "nat-fork", 1);

        // Large unrelated body sentinel on a separate thread (must never escape list stage)
        insert_thread(&conn, "tid-unrelated", "Unrelated filler", None, json!({}));
        insert_binding(&conn, "tid-unrelated", "nat-unrelated", 1);
        let huge = format!("{BODY_SENTINEL} {}", "x".repeat(200 * 1024));
        insert_user_message(&conn, "tid-unrelated", 1, &huge);
    }

    let wrapper = load_t3code_wrapper();

    // 1. list_sessions
    let list_res = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest: driver_manifest.clone(),
            driver_dir: driver_dir.clone(),
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper.clone()],
            method: "list_sessions".to_string(),
            source: json!({ "location": db_path }),
            params: json!({}),
            timeout: Duration::from_secs(15),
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
    .expect("t3code list_sessions");

    let ids: Vec<&str> = list_res
        .run_result
        .session_descriptors
        .iter()
        .map(|d| d.external_id.as_str())
        .collect();
    assert!(ids.contains(&"t3code:tid-normal"));
    assert!(ids.contains(&"t3code:tid-delegate"));
    assert!(ids.contains(&"t3code:tid-fork"));
    // Zero duplicate claim: claimed native IDs do NOT appear standalone
    assert!(!ids.contains(&"nat-seg1"));
    assert!(!ids.contains(&"nat-seg2"));
    assert!(!ids.contains(&"nat-delegate"));
    assert!(!ids.contains(&"nat-fork"));
    // importBase stays native
    assert!(ids.contains(&"nat-import"));
    // Deleted and mirror rows excluded
    assert!(!ids.contains(&"t3code:tid-deleted"));
    assert!(!ids.iter().any(|id| id.contains("thread:subagent:")));
    // Low-memory contract: list payload never contains body sentinel
    let serialized_list = serde_json::to_string(&list_res.run_result.session_descriptors).unwrap();
    assert!(!serialized_list.contains(BODY_SENTINEL));

    // 2. read_session on normal multi-segment thread (verifies stitching + subagent remapping + attribution)
    let normal_res = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest: driver_manifest.clone(),
            driver_dir: driver_dir.clone(),
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper.clone()],
            method: "read_session".to_string(),
            source: json!({ "location": db_path }),
            params: json!({ "session_id": "t3code:tid-normal" }),
            timeout: Duration::from_secs(15),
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
    .expect("t3code read normal thread");

    let main_session = normal_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-normal")
        .expect("main stitched session");
    assert_eq!(main_session.adapter_id, "codex");
    assert_eq!(main_session.session.turns.len(), 2);
    assert_eq!(
        main_session.session.turns[0].prompt,
        "Clean stitched prompt"
    );
    assert_eq!(main_session.session.turns[1].prompt, "Raw seg2");

    // Remapped child subagent + parent_external_id + anchor child_external_id
    let child_session = normal_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-normal:subagent:nat-sub")
        .expect("remapped subagent session");
    assert_eq!(child_session.adapter_id, "codex");
    assert_eq!(child_session.session.user_visible, Some(false));
    let child_purpose: Value =
        serde_json::from_str(child_session.session.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(
        child_purpose
            .get("parent_external_id")
            .and_then(Value::as_str),
        Some("t3code:tid-normal")
    );
    let anchor_meta: Value = serde_json::from_str(
        main_session.session.turns[0].parts[1]
            .metadata_json
            .as_deref()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        anchor_meta.get("child_external_id").and_then(Value::as_str),
        Some("t3code:tid-normal:subagent:nat-sub")
    );

    // 3. read_session on delegate_task thread (exact 8-key purpose)
    let del_res = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest: driver_manifest.clone(),
            driver_dir: driver_dir.clone(),
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper.clone()],
            method: "read_session".to_string(),
            source: json!({ "location": db_path }),
            params: json!({ "session_id": "t3code:tid-delegate" }),
            timeout: Duration::from_secs(15),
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
    .expect("t3code read delegate thread");
    let delegated = del_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-delegate")
        .expect("delegated session");
    assert_eq!(delegated.adapter_id, "codex");
    assert_eq!(delegated.session.user_visible, Some(true));
    let del_purpose: Value =
        serde_json::from_str(delegated.session.execution_purpose.as_deref().unwrap()).unwrap();
    assert_eq!(
        del_purpose,
        json!({
            "kind": "delegate_task",
            "parent_external_id": "t3code:tid-normal",
            "parent_turn_index": null,
            "agent_role": null,
            "spawn_anchor": null,
            "delegated_from": "agent:orchestrator",
            "parent_thread_id": "tid-normal",
            "relationship_to_parent": "subagent"
        })
    );

    // 4. read_session on user fork thread (must have execution_purpose == null)
    let fork_res = run_wrapped_embedded_js(
        WrappedDriverRequest {
            driver_manifest,
            driver_dir,
            driver_entry: "driver.mjs".to_string(),
            wrappers: vec![wrapper],
            method: "read_session".to_string(),
            source: json!({ "location": db_path }),
            params: json!({ "session_id": "t3code:tid-fork" }),
            timeout: Duration::from_secs(15),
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
    .expect("t3code read fork thread");
    let forked = fork_res
        .attributed_sessions
        .iter()
        .find(|s| s.session.external_id == "t3code:tid-fork")
        .expect("forked session");
    assert_eq!(forked.adapter_id, "codex");
    assert_eq!(forked.session.execution_purpose, None);
}
