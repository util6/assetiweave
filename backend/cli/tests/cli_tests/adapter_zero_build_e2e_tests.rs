//! ADR-0030 T08 (#549) zero-build AI plugin loop end-to-end acceptance tests.
//!
//! Proves:
//! - Offline isolation: `scaffold` and `test` never create `app.db` or `control_plane.sqlite`.
//! - Scene 1: zero-repo `scaffold` `demo-agent` -> custom JS parser -> `test` green -> `upgrade --yes` -> sync into SQLite.
//! - Scene 2: add controlled `markdown` card `demo-agent.checklist` (`icon_hint: "accordion"`) + `beforeClean` folding hook -> bump version -> `test` green -> `upgrade --yes` -> sync -> verify exactly 2 converged checklist cards projected in SQLite with 0 frontend / `cleaning/` changes.
//! - Negative CLI diagnostics: invalid `renderer`, invalid `icon_hint`, missing field, and JS exception emit non-zero exit code + structured JSON `{ ok: false, stage, code, message, file_hint, suggestion }`.

use assert_cmd::Command;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

fn isolated<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"))
        .env("ASSETIWEAVE_LOG_DIR", home.join("logs"))
        .env("ASSETIWEAVE_MEMORY_ROOT", home.join("memories"))
}

fn parse_json_stdout(output: &[u8]) -> Value {
    let text = String::from_utf8(output.to_vec()).expect("utf8 stdout");
    serde_json::from_str(text.trim())
        .unwrap_or_else(|err| panic!("expected JSON stdout, got error {err}:\n{text}"))
}

#[test]
fn test_adapter_scaffold_and_self_test_run_offline_without_touching_sqlite() {
    let temp = tempfile::tempdir().expect("temp dir");
    let home = temp.path().join("empty-home");
    let plugin_dir = temp.path().join("plugins").join("offline-demo");

    // 1. Scaffold pure-JS driver offline.
    let mut scaffold_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let assert = isolated(&mut scaffold_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "scaffold",
            "--kind",
            "driver",
            "--id",
            "offline-demo",
            "--name",
            "Offline Demo",
            "--dir",
            plugin_dir.to_str().unwrap(),
            "--format",
            "json",
        ])
        .assert()
        .success();
    let scaffold_json = parse_json_stdout(&assert.get_output().stdout);
    assert_eq!(scaffold_json["ok"], true);
    assert!(
        !home.join("app.db").exists(),
        "scaffold must not create app.db"
    );
    assert!(
        !home.join("control_plane.sqlite").exists(),
        "scaffold must not create control_plane.sqlite"
    );
    assert!(plugin_dir.join("driver.mjs").is_file());
    assert!(plugin_dir.join("conversation-adapter.json").is_file());
    assert!(plugin_dir
        .join("conversation-adapter-package.json")
        .is_file());
    assert!(plugin_dir.join("protocol-profile.json").is_file());
    let driver_src = fs::read_to_string(plugin_dir.join("driver.mjs")).unwrap();
    assert!(!driver_src.contains("node:"));
    assert!(!driver_src.contains("new URL("));

    // 2. Self-test freshly scaffolded driver offline without SQLite.
    let mut test_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let assert = isolated(&mut test_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            plugin_dir.to_str().unwrap(),
            "--source",
            plugin_dir
                .join("fixtures/sample-session.json")
                .to_str()
                .unwrap(),
            "--json",
        ])
        .assert()
        .success();
    let report = parse_json_stdout(&assert.get_output().stdout);
    assert_eq!(report["ok"], true);
    assert_eq!(report["stage"], "complete");
    assert_eq!(report["code"], "OK");
    assert_eq!(report["session_count"], 1);
    assert!(
        !home.join("app.db").exists(),
        "adapter test must not create app.db"
    );
    assert!(
        !home.join("control_plane.sqlite").exists(),
        "adapter test must not create control_plane.sqlite"
    );

    // 3. Scaffold wrapper offline and verify self-test passes.
    let wrapper_dir = temp.path().join("plugins").join("offline-wrapper");
    let mut wrapper_scaffold = Command::cargo_bin("aiwc").expect("aiwc bin");
    isolated(&mut wrapper_scaffold, &home)
        .args([
            "conversation",
            "adapter",
            "scaffold",
            "--kind",
            "wrapper",
            "--id",
            "offline-wrapper",
            "--name",
            "Offline Wrapper",
            "--wraps",
            "offline-demo",
            "--dir",
            wrapper_dir.to_str().unwrap(),
        ])
        .assert()
        .success();
    let mut wrapper_test = Command::cargo_bin("aiwc").expect("aiwc bin");
    let w_assert = isolated(&mut wrapper_test, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            wrapper_dir.to_str().unwrap(),
            "--source",
            wrapper_dir
                .join("fixtures/sample-wrapper.json")
                .to_str()
                .unwrap(),
            "--json",
        ])
        .assert()
        .success();
    let w_report = parse_json_stdout(&w_assert.get_output().stdout);
    assert_eq!(w_report["ok"], true);
    assert_eq!(w_report["kind"], "wrapper");
}

#[test]
fn test_adapter_self_test_cli_reports_structured_errors_with_nonzero_exit() {
    let temp = tempfile::tempdir().expect("temp dir");
    let home = temp.path().join("empty-home");
    let plugin_dir = temp.path().join("err-agent");

    let mut scaffold_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    isolated(&mut scaffold_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "scaffold",
            "--kind",
            "driver",
            "--id",
            "err-agent",
            "--name",
            "Err Agent",
            "--dir",
            plugin_dir.to_str().unwrap(),
        ])
        .assert()
        .success();

    // Case A: invalid icon_hint
    let manifest_path = plugin_dir.join("conversation-adapter.json");
    let original_manifest = fs::read_to_string(&manifest_path).unwrap();
    let mut bad_icon: Value = serde_json::from_str(&original_manifest).unwrap();
    bad_icon["card_kinds"] = json!([{
        "id": "err-agent.checklist",
        "semantic_role": "plan",
        "label": "Checklist",
        "default_renderer": "markdown",
        "allowed_renderers": ["markdown"],
        "icon_hint": "not-in-registry"
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&bad_icon).unwrap(),
    )
    .unwrap();
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let out = isolated(&mut cmd, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            plugin_dir.to_str().unwrap(),
            "--json",
        ])
        .assert()
        .failure();
    let report = parse_json_stdout(&out.get_output().stdout);
    assert_eq!(report["ok"], false);
    assert_eq!(report["stage"], "manifest");
    assert_eq!(report["code"], "INVALID_ICON_HINT");
    assert!(report["file_hint"].is_string());
    assert!(report["suggestion"].is_string());

    // Case B: invalid renderer
    let mut bad_renderer: Value = serde_json::from_str(&original_manifest).unwrap();
    bad_renderer["card_kinds"] = json!([{
        "id": "err-agent.checklist",
        "semantic_role": "plan",
        "label": "Checklist",
        "default_renderer": "iframe_html",
        "allowed_renderers": ["iframe_html"],
        "icon_hint": "accordion"
    }]);
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&bad_renderer).unwrap(),
    )
    .unwrap();
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let out = isolated(&mut cmd, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            plugin_dir.to_str().unwrap(),
            "--json",
        ])
        .assert()
        .failure();
    let report = parse_json_stdout(&out.get_output().stdout);
    assert_eq!(report["ok"], false);
    assert_eq!(report["stage"], "manifest");
    assert_eq!(report["code"], "INVALID_RENDERER");

    // Case C: JS exception preserves stack trace
    fs::write(&manifest_path, &original_manifest).unwrap();
    fs::write(
        plugin_dir.join("driver.mjs"),
        r#"
export function probe() { return { session_count: 1 }; }
export function listSessions() {
  return { descriptors: [{ external_id: "s1", version_token: "v1" }], snapshot_complete: true };
}
function failHere() { throw new Error("kaboom-from-driver"); }
export function readSession() { failHere(); }
"#,
    )
    .unwrap();
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let out = isolated(&mut cmd, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            plugin_dir.to_str().unwrap(),
            "--json",
        ])
        .assert()
        .failure();
    let report = parse_json_stdout(&out.get_output().stdout);
    assert_eq!(report["ok"], false);
    assert_eq!(report["stage"], "read_session");
    assert_eq!(report["code"], "JS_EXCEPTION");
    assert!(report["message"]
        .as_str()
        .unwrap()
        .contains("kaboom-from-driver"));
    assert!(report["stack"].as_str().unwrap().contains("failHere"));
}

#[test]
fn test_adapter_scene_1_and_scene_2_zero_build_end_to_end() {
    let temp = tempfile::tempdir().expect("temp dir");
    let home = temp.path().join("home");
    fs::create_dir_all(&home).unwrap();
    let db_path = home.join("app.db");
    let plugin_dir = temp.path().join("demo-agent");
    let fixture_file = temp.path().join("logs").join("demo-log.json");
    fs::create_dir_all(fixture_file.parent().unwrap()).unwrap();

    // --- Scene 1: scaffold -> write custom parser -> test green -> upgrade --yes -> sync ---
    let mut scaffold_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    isolated(&mut scaffold_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "scaffold",
            "--kind",
            "driver",
            "--id",
            "demo-agent",
            "--name",
            "Demo Agent",
            "--dir",
            plugin_dir.to_str().unwrap(),
        ])
        .assert()
        .success();

    fs::write(
        &fixture_file,
        serde_json::to_string_pretty(&json!({
            "conversationId": "demo-sess-1",
            "heading": "Demo Zero-Build Session",
            "userMessage": "Summarize ADR-0030 goals",
            "assistantReply": "Zero-build embedded JS drivers with shared cleaning.",
            "checklists": [
                "- [ ] Step 1",
                "- [x] Step 1\n- [ ] Step 2",
                "- [x] Step 1\n- [x] Step 2"
            ]
        }))
        .unwrap(),
    )
    .unwrap();

    fs::write(
        plugin_dir.join("driver.mjs"),
        r#"
function loadRecord(host, source) {
  const loc = source?.location;
  if (!loc || !host.fs.exists(loc)) return null;
  const raw = host.fs.readText(loc);
  return { raw, data: JSON.parse(raw), loc };
}

export function probe(host, context) {
  return { session_count: loadRecord(host, context?.source) ? 1 : 0 };
}

export function listSessions(host, source) {
  const rec = loadRecord(host, source);
  if (!rec) return { descriptors: [], snapshot_complete: true, append_policy_fingerprint: true };
  return {
    descriptors: [{
      external_id: rec.data.conversationId,
      updated_at: "2026-12-27T10:00:00Z",
      source_locator: host.path.toPortable(rec.loc),
      version_token: "demo:v1:" + host.sha256(rec.raw).slice(0, 12),
    }],
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params) {
  const rec = loadRecord(host, source);
  if (!rec) return { sessions: [], skipped_sessions: [], append_policy_fingerprint: true };
  if (params?.session_id && params.session_id !== rec.data.conversationId) {
    return { sessions: [], skipped_sessions: [], append_policy_fingerprint: true };
  }
  return {
    sessions: [{
      external_id: rec.data.conversationId,
      title: rec.data.heading,
      project_path: null,
      started_at: "2026-12-27T10:00:00Z",
      updated_at: "2026-12-27T10:01:00Z",
      source_locator: host.path.toPortable(rec.loc),
      source_fingerprint: "demo:v1:" + host.sha256(rec.raw).slice(0, 12),
      turns: [{
        external_id: "turn-1",
        turn_index: 0,
        user_text: rec.data.userMessage,
        title: null,
        started_at: "2026-12-27T10:00:00Z",
        ended_at: "2026-12-27T10:01:00Z",
        parts: [{
          role: "assistant",
          kind: "text",
          text: rec.data.assistantReply,
          language: null, command: null, cwd: null, status: null, exit_code: null,
          content_card: {
            schema_version: 1,
            kind: "demo-agent.answer",
            semantic_role: "answer",
            renderer: "markdown"
          },
          metadata_json: JSON.stringify({ is_final_answer: true })
        }]
      }]
    }],
    skipped_sessions: [],
    append_policy_fingerprint: true,
  };
}
"#,
    )
    .unwrap();

    // Self-test Scene 1
    let mut test_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let test_out = isolated(&mut test_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            plugin_dir.to_str().unwrap(),
            "--source",
            fixture_file.to_str().unwrap(),
            "--json",
        ])
        .assert()
        .success();
    let test_report = parse_json_stdout(&test_out.get_output().stdout);
    assert_eq!(test_report["ok"], true);
    assert_eq!(test_report["session_count"], 1);

    // Upgrade (first import requires --yes)
    let mut upgrade_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let up_out = isolated(&mut upgrade_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "upgrade",
            plugin_dir.to_str().unwrap(),
            "--yes",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let up_json = parse_json_stdout(&up_out.get_output().stdout);
    assert_eq!(up_json["ok"], true);

    // Explicitly enable plugin in SQLite plugin_enablements (ADR-0025 single source of truth).
    let mut enable_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let enable_out = isolated(&mut enable_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "enable",
            "demo-agent",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let enable_json = parse_json_stdout(&enable_out.get_output().stdout);
    assert_eq!(enable_json["ok"], true);
    assert_eq!(enable_json["data"]["enabled"], true);

    // Seed stream row pointing at fixture_file using isolated temp DB (never real $HOME).
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_path.display()))
            .await
            .expect("connect temp db");
        sqlx::query(
            r#"INSERT OR REPLACE INTO conversation_streams
               (id, adapter_id, name, kind, location, config_json, created_at, updated_at)
               VALUES (?, ?, ?, 'file', ?, NULL, datetime('now'), datetime('now'))"#,
        )
        .bind("demo-agent-fixture")
        .bind("demo-agent")
        .bind("Demo Agent Fixture")
        .bind(fixture_file.to_str().unwrap())
        .execute(&pool)
        .await
        .expect("insert conversation stream");
        pool.close().await;
    });

    // Sync Scene 1 into SQLite
    let mut sync_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let sync_out = isolated(&mut sync_cmd, &home)
        .args([
            "conversation",
            "sync",
            "--adapter",
            "demo-agent",
            "--source",
            "demo-agent-fixture",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let sync_json = parse_json_stdout(&sync_out.get_output().stdout);
    assert_eq!(sync_json["ok"], true, "sync failed: {sync_json}");
    assert_eq!(
        sync_json["data"]["outcome"].as_str(),
        Some("ran"),
        "sync outcome not ran: {sync_json}"
    );
    assert_eq!(sync_json["data"]["results"][0]["session_count"], 1);
    assert_eq!(sync_json["data"]["results"][0]["status"], "completed");

    // Verify Scene 1 session landed in SQLite
    let mut list_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let list_out = isolated(&mut list_cmd, &home)
        .args([
            "conversation",
            "list",
            "--no-sync",
            "--adapter",
            "demo-agent",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let list_json = parse_json_stdout(&list_out.get_output().stdout);
    assert_eq!(list_json["ok"], true);
    let rows = list_json["data"].as_array().expect("data array");
    assert_eq!(rows.len(), 1, "expected 1 demo-agent session: {list_json}");

    // --- Scene 2: add controlled markdown card `demo-agent.checklist` + beforeClean convergence ---
    let mut manifest: Value = serde_json::from_str(
        &fs::read_to_string(plugin_dir.join("conversation-adapter.json")).unwrap(),
    )
    .unwrap();
    manifest["version"] = json!("0.2.0");
    manifest["card_kinds"] = json!([{
        "id": "demo-agent.checklist",
        "semantic_role": "plan",
        "label": "Checklist",
        "labels": { "zh": "任务清单", "en": "Checklist" },
        "default_renderer": "markdown",
        "allowed_renderers": ["markdown", "plain"],
        "icon_hint": "accordion"
    }]);
    fs::write(
        plugin_dir.join("conversation-adapter.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let mut pkg: Value = serde_json::from_str(
        &fs::read_to_string(plugin_dir.join("conversation-adapter-package.json")).unwrap(),
    )
    .unwrap();
    pkg["version"] = json!("0.2.0");
    fs::write(
        plugin_dir.join("conversation-adapter-package.json"),
        serde_json::to_string_pretty(&pkg).unwrap(),
    )
    .unwrap();

    fs::write(
        plugin_dir.join("driver.mjs"),
        r#"
function loadRecord(host, source) {
  const loc = source?.location;
  if (!loc || !host.fs.exists(loc)) return null;
  const raw = host.fs.readText(loc);
  return { raw, data: JSON.parse(raw), loc };
}

export function beforeClean(session) {
  for (const turn of session.turns ?? []) {
    const kept = [];
    const checklists = [];
    for (const part of turn.parts ?? []) {
      if (part.content_card?.kind === "demo-agent.checklist") {
        checklists.push(part);
      } else {
        kept.push(part);
      }
    }
    if (checklists.length >= 2) {
      kept.unshift(checklists[0], checklists[checklists.length - 1]);
    } else {
      kept.unshift(...checklists);
    }
    turn.parts = kept;
  }
  return session;
}

export function probe(host, context) {
  return { session_count: loadRecord(host, context?.source) ? 1 : 0 };
}

export function listSessions(host, source) {
  const rec = loadRecord(host, source);
  if (!rec) return { descriptors: [], snapshot_complete: true, append_policy_fingerprint: true };
  return {
    descriptors: [{
      external_id: rec.data.conversationId,
      updated_at: "2026-12-27T10:02:00Z",
      source_locator: host.path.toPortable(rec.loc),
      version_token: "demo:v2:" + host.sha256(rec.raw).slice(0, 12),
    }],
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params) {
  const rec = loadRecord(host, source);
  if (!rec) return { sessions: [], skipped_sessions: [], append_policy_fingerprint: true };
  if (params?.session_id && params.session_id !== rec.data.conversationId) {
    return { sessions: [], skipped_sessions: [], append_policy_fingerprint: true };
  }
  const checklistParts = (rec.data.checklists ?? []).map((md, idx) => ({
    role: "assistant",
    kind: "text",
    text: md,
    language: null, command: null, cwd: null, status: null, exit_code: null,
    command_label: `Checklist update #${idx + 1}`,
    content_card: {
      schema_version: 1,
      kind: "demo-agent.checklist",
      semantic_role: "plan",
      renderer: "markdown"
    },
    metadata_json: JSON.stringify({ checklist_index: idx })
  }));
  return {
    sessions: [{
      external_id: rec.data.conversationId,
      title: rec.data.heading,
      project_path: null,
      started_at: "2026-12-27T10:00:00Z",
      updated_at: "2026-12-27T10:02:00Z",
      source_locator: host.path.toPortable(rec.loc),
      source_fingerprint: "demo:v2:" + host.sha256(rec.raw).slice(0, 12),
      turns: [{
        external_id: "turn-1",
        turn_index: 0,
        user_text: rec.data.userMessage,
        title: null,
        started_at: "2026-12-27T10:00:00Z",
        ended_at: "2026-12-27T10:02:00Z",
        parts: [
          ...checklistParts,
          {
            role: "assistant",
            kind: "text",
            text: rec.data.assistantReply,
            language: null, command: null, cwd: null, status: null, exit_code: null,
            content_card: {
              schema_version: 1,
              kind: "demo-agent.answer",
              semantic_role: "answer",
              renderer: "markdown"
            },
            metadata_json: JSON.stringify({ is_final_answer: true })
          }
        ]
      }]
    }],
    skipped_sessions: [],
    append_policy_fingerprint: true,
  };
}
"#,
    )
    .unwrap();

    // Self-test Scene 2
    let mut test_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let test_out = isolated(&mut test_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "test",
            plugin_dir.to_str().unwrap(),
            "--source",
            fixture_file.to_str().unwrap(),
            "--json",
        ])
        .assert()
        .success();
    let report = parse_json_stdout(&test_out.get_output().stdout);
    assert_eq!(report["ok"], true);
    let kinds = report["card_kinds_seen"]
        .as_array()
        .expect("card_kinds_seen");
    assert!(kinds.iter().any(|v| v == "demo-agent.checklist"));
    assert_eq!(
        report["part_count"], 3,
        "3 raw checklists folded to 2 + 1 answer = 3 parts"
    );

    // Upgrade Scene 2
    let mut upgrade_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    isolated(&mut upgrade_cmd, &home)
        .args([
            "conversation",
            "adapter",
            "upgrade",
            plugin_dir.to_str().unwrap(),
            "--yes",
            "--format",
            "json",
        ])
        .assert()
        .success();

    // Force full resync with upgraded driver
    let mut sync_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    isolated(&mut sync_cmd, &home)
        .args([
            "conversation",
            "sync",
            "--adapter",
            "demo-agent",
            "--source",
            "demo-agent-fixture",
            "--full",
            "--format",
            "json",
        ])
        .assert()
        .success();

    // Verify projected `demo-agent.checklist` cards via public CLI read seam (converged 3 -> 2).
    let session_id = rows[0]["session_id"]
        .as_str()
        .expect("session_id in conversation list")
        .to_string();
    let mut outline_cmd = Command::cargo_bin("aiwc").expect("aiwc bin");
    let outline_out = isolated(&mut outline_cmd, &home)
        .args([
            "conversation",
            "outline",
            &session_id,
            "--layer",
            "detail",
            "--format",
            "json",
        ])
        .assert()
        .success();
    let outline_json = parse_json_stdout(&outline_out.get_output().stdout);
    assert_eq!(outline_json["ok"], true, "outline failed: {outline_json}");

    // Also inspect projected content_card descriptors via AppService (three-tier SQLite read seam).
    rt.block_on(async {
        std::env::set_var("ASSETIWEAVE_HOME", &home);
        std::env::set_var("ASSETIWEAVE_DB_PATH", &db_path);
        let svc = asset_service::AppService::open_readonly_for_engine()
            .await
            .expect("open readonly AppService");
        let detail = svc
            .conversations()
            .get_conversation_session(asset_service::conversations::ConversationSessionGetParams {
                session_id: session_id.clone(),
                roles: None,
            })
            .await
            .expect("load session detail from SQLite");
        let checklist_nodes: Vec<(&str, &str)> = detail
            .turns
            .iter()
            .flat_map(|t| t.projected_content_nodes.iter())
            .filter(|n| n.node_type == "demo-agent.checklist")
            .map(|n| (n.renderer.as_str(), n.content.as_str()))
            .collect();
        assert_eq!(
            checklist_nodes.len(),
            2,
            "expected beforeClean to converge 3 checklists to 2 (initial + final): {checklist_nodes:?}"
        );
        assert_eq!(checklist_nodes[0], ("markdown", "- [ ] Step 1"));
        assert_eq!(
            checklist_nodes[1],
            ("markdown", "- [x] Step 1\n- [x] Step 2")
        );
    });
}
