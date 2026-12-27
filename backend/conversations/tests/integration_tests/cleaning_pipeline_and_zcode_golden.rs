use super::*;
use conversations::{
    cleaning_core_content_digest, materialize_cleaning_runtime_scripts_at,
    run_embedded_clean_sessions_at, run_embedded_command_projection_at, run_embedded_js_driver,
    run_embedded_reproject_at, ConversationAdapterManifest, ConversationCommandProjectionPart,
    EmbeddedJsRequest, ReprojectStoredSessionPayload,
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::time::Duration;
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn setup_cleaning_dir() -> (TempDir, PathBuf) {
    let dir = TempDir::new().expect("temp cleaning dir");
    let cleaning_dir = dir.path().join("cleaning");
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).expect("materialize cleaning");
    (dir, cleaning_dir)
}

fn seed_rich_zcode_db(db_path: &Path) {
    let conn = Connection::open(db_path).expect("open zcode sqlite");
    conn.execute_batch(
        r#"
        CREATE TABLE session (
            id TEXT PRIMARY KEY,
            title TEXT,
            directory TEXT,
            time_updated INTEGER
        );
        CREATE TABLE message (
            id TEXT PRIMARY KEY,
            session_id TEXT,
            time_created INTEGER,
            data TEXT
        );
        CREATE TABLE part (
            id TEXT PRIMARY KEY,
            message_id TEXT,
            session_id TEXT,
            time_created INTEGER,
            data TEXT
        );
        "#,
    )
    .expect("create schema");

    conn.execute(
        "INSERT INTO session (id, title, directory, time_updated) VALUES (?1, ?2, ?3, ?4)",
        ("z-gold-1", "Golden Check", "/repo", 1_700_000_200_000i64),
    )
    .unwrap();

    // Turn 1: user message with system-reminder envelope + user_request + skill mention
    conn.execute(
        "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
        (
            "m1",
            "z-gold-1",
            1_700_000_100_000i64,
            json!({ "role": "user" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p1",
            "m1",
            "z-gold-1",
            1_700_000_100_000i64,
            json!({
                "type": "text",
                "text": "<system-reminder>env info</system-reminder>\n<user_request>请用 $code-review检查这两个文件</user_request>"
            })
            .to_string(),
        ),
    )
    .unwrap();

    // Assistant structured read_file tool call -> ambient card
    conn.execute(
        "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
        (
            "m2",
            "z-gold-1",
            1_700_000_101_000i64,
            json!({ "role": "assistant", "modelID": "glm-4.6", "tokens": { "input": 100, "output": 20 } }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p2",
            "m2",
            "z-gold-1",
            1_700_000_101_000i64,
            json!({
                "type": "tool",
                "tool": "read_file",
                "callID": "call-read-1",
                "cwd": "/repo",
                "state": {
                    "input": { "file_path": "src/main.rs", "start_line": 1, "end_line": 20 },
                    "output": "fn main() {}"
                }
            })
            .to_string(),
        ),
    )
    .unwrap();

    // Synthetic user wire frame -> absorbed into active turn, NOT a new turn
    conn.execute(
        "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
        (
            "m3",
            "z-gold-1",
            1_700_000_102_000i64,
            json!({ "role": "user" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p3",
            "m3",
            "z-gold-1",
            1_700_000_102_000i64,
            json!({ "type": "text", "synthetic": true, "text": "Tool heartbeat ready" })
                .to_string(),
        ),
    )
    .unwrap();

    // Assistant shell command + ANSI/envelope result (no final answer yet)
    conn.execute(
        "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
        (
            "m4",
            "z-gold-1",
            1_700_000_103_000i64,
            json!({ "role": "assistant", "modelID": "glm-4.6", "tokens": { "input": 50, "output": 10 } }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p4",
            "m4",
            "z-gold-1",
            1_700_000_103_000i64,
            json!({
                "type": "tool",
                "callID": "call-cmd-1",
                "command": "cargo test",
                "cwd": "/repo",
                "status": "failed",
                "exit_code": 1,
                "output": "Script completed\nWall time: 0.2s\nOutput:\n\u{001b}[31merror: failed\u{001b}[0m"
            })
            .to_string(),
        ),
    )
    .unwrap();

    // Interrupted continuation user turn ("继续") -> merged into Turn 1
    conn.execute(
        "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
        (
            "m5",
            "z-gold-1",
            1_700_000_104_000i64,
            json!({ "role": "user" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p5",
            "m5",
            "z-gold-1",
            1_700_000_104_000i64,
            json!({ "type": "text", "text": "继续" }).to_string(),
        ),
    )
    .unwrap();

    // Assistant multi-file diff + final answer
    conn.execute(
        "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
        (
            "m6",
            "z-gold-1",
            1_700_000_105_000i64,
            json!({ "role": "assistant", "modelID": "glm-4.6", "tokens": { "input": 30, "output": 40 } }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p6",
            "m6",
            "z-gold-1",
            1_700_000_105_000i64,
            json!({
                "type": "patch",
                "patch": "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-old\n+new\ndiff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-1\n+2"
            })
            .to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p7",
            "m6",
            "z-gold-1",
            1_700_000_106_000i64,
            json!({ "type": "text", "text": "All fixed." }).to_string(),
        ),
    )
    .unwrap();
}

#[tokio::test]
async fn zcode_embedded_js_plus_cleaning_matches_legacy_golden_semantics() {
    let fixture_dir = TempDir::new().unwrap();
    let db_path = fixture_dir.path().join("db.sqlite");
    seed_rich_zcode_db(&db_path);
    let (_clean_tmp, cleaning_dir) = setup_cleaning_dir();

    let driver_dir = repo_root().join("builtin-assets/adapters/drivers/zcode");
    let manifest_text = fs::read_to_string(driver_dir.join("conversation-adapter.json")).unwrap();
    let manifest: ConversationAdapterManifest = serde_json::from_str(&manifest_text).unwrap();

    let mut req = EmbeddedJsRequest::for_driver(
        driver_dir,
        "driver.mjs".to_string(),
        "read_session".to_string(),
        json!({ "location": db_path }),
        json!({ "session_id": "z-gold-1" }),
        Some(manifest),
        Duration::from_secs(15),
    );
    req.cleaning_dir = Some(cleaning_dir);

    let res = run_embedded_js_driver(req, None, None)
        .await
        .expect("zcode embedded read_session with cleaning");
    assert_eq!(res.sessions.len(), 1);
    let session = &res.sessions[0];

    // Interrupted continuation turn "继续" folded into Turn 0 -> exactly 1 turn!
    assert_eq!(session.turns.len(), 1);
    let turn = &session.turns[0];
    assert_eq!(turn.prompt, "请用 $code-review检查这两个文件");

    // Skill mention extracted with exact UTF-16 offsets against Chinese right boundary.
    assert_eq!(turn.skill_mentions.len(), 1);
    let mention = &turn.skill_mentions[0];
    assert_eq!(mention.slug, "code-review");
    let utf16_units: Vec<u16> = turn.prompt.encode_utf16().collect();
    let slice = String::from_utf16(
        &utf16_units[mention.char_start.unwrap() as usize..mention.char_end.unwrap() as usize],
    )
    .unwrap();
    assert_eq!(slice, "$code-review");

    // Tokens merged across interrupted turns: (100+50+30)=180 input, (20+10+40)=70 output.
    let usage = turn.usage.as_ref().expect("merged usage");
    assert_eq!(usage.input_tokens, 180);
    assert_eq!(usage.output_tokens, 70);

    // Check parts: envelope, read ambient, synthetic absorbed ambient, command, ANSI-stripped result,
    // continuation separator, 2 split diff parts (a.rs, b.rs), final answer.
    let kinds: Vec<String> = turn
        .parts
        .iter()
        .map(|p| {
            p.content_card
                .as_ref()
                .map(|c| c.kind.clone())
                .unwrap_or_else(|| format!("{:?}", p.kind))
        })
        .collect();
    assert_eq!(kinds[0], "prompt_envelope");
    let ambient_texts: Vec<&str> = turn
        .parts
        .iter()
        .filter(|p| p.content_card.as_ref().map(|c| c.kind.as_str()) == Some("zcode.ambient"))
        .filter_map(|p| p.text.as_deref())
        .collect();
    assert!(
        ambient_texts
            .iter()
            .any(|t| t.contains("Read /repo/src/main.rs#L1-20")),
        "missing read ambient action in: {ambient_texts:?} (all parts: {:#?})",
        turn.parts
    );
    assert!(
        ambient_texts
            .iter()
            .any(|t| t.contains("Tool heartbeat ready")),
        "missing synthetic absorbed frame in: {ambient_texts:?}"
    );
    assert!(turn
        .parts
        .iter()
        .any(|p| { p.text.as_deref() == Some("error: failed") && p.exit_code == Some(1) }));
    assert!(turn.parts.iter().any(|p| {
        p.metadata_json
            .as_deref()
            .is_some_and(|m| m.contains("continuation_merged"))
    }));
    let diff_parts: Vec<_> = turn
        .parts
        .iter()
        .filter(|p| p.kind == conversations::ConversationPartKind::FileChange)
        .collect();
    assert_eq!(diff_parts.len(), 2);
    assert!(diff_parts[0].metadata_json.as_deref().is_some_and(|m| m
        .contains(r#""file_path":"a.rs""#)
        && m.contains(r#""file_change_index":1"#)));
    assert!(diff_parts[1].metadata_json.as_deref().is_some_and(|m| m
        .contains(r#""file_path":"b.rs""#)
        && m.contains(r#""file_change_index":2"#)));
    assert_eq!(
        turn.parts.last().and_then(|p| p.text.as_deref()),
        Some("All fixed.")
    );
}

#[tokio::test]
async fn cleaning_eight_pass_pipeline_regex_utf16_budgets_and_override_in_quickjs() {
    let (_clean_tmp, cleaning_dir) = setup_cleaning_dir();

    // 1. UTF-16 skill mentions with emoji surrogate pairs, Chinese right boundary, masked code/URL.
    // 2. Four-tier text budget: answer (1 MiB), secondary (512 KiB), envelope (64 KiB), standard (96 KiB + 24 KiB browse compact).
    // 3. continuationRulesOverride injected from host merges custom exact phrase.
    let big_answer = "a".repeat(1_050_000);
    let big_secondary = "s".repeat(530_000);
    let big_envelope = "e".repeat(70_000);
    let big_tool_lines: String = (0..3000)
        .map(|i| format!("line {i} ok payload\n"))
        .collect();
    let prompt_with_emoji =
        "😀 用 $my-skill检查 和 /other-skill，跳过 `$ignored-code` 和 https://example.com/$nope";

    let sessions = json!([
        {
            "external_id": "clean-test-1",
            "turns": [
                {
                    "turn_index": 0,
                    "user_text": prompt_with_emoji,
                    "parts": [
                        {
                            "role": "system",
                            "kind": "metadata",
                            "text": big_envelope,
                            "content_card": { "schema_version": 1, "kind": "prompt_envelope", "semantic_role": "ambient", "renderer": "accordion" }
                        },
                        {
                            "role": "tool",
                            "kind": "tool",
                            "text": big_tool_lines,
                            "content_card": { "schema_version": 1, "kind": "demo.result", "renderer": "terminal_output" }
                        },
                        {
                            "role": "assistant",
                            "kind": "text",
                            "text": big_secondary,
                            "content_card": { "schema_version": 1, "kind": "demo.plan", "semantic_role": "plan", "renderer": "markdown" }
                        },
                        {
                            "role": "assistant",
                            "kind": "text",
                            "text": "",
                            "content_card": { "schema_version": 1, "kind": "demo.answer", "renderer": "markdown" }
                        }
                    ]
                },
                {
                    "turn_index": 1,
                    "user_text": "go ahead custom",
                    "parts": [
                        {
                            "role": "assistant",
                            "kind": "text",
                            "text": big_answer,
                            "content_card": { "schema_version": 1, "kind": "demo.answer", "renderer": "markdown" }
                        }
                    ]
                }
            ]
        }
    ]);

    let options = json!({
        "adapterPrefix": "demo",
        "continuationRulesOverride": {
            "exact_phrases": ["go ahead custom"]
        }
    });

    let cleaned = run_embedded_clean_sessions_at(sessions, options, Some(cleaning_dir))
        .await
        .expect("run cleanSessions");
    let arr = cleaned.as_array().expect("cleaned array");
    assert_eq!(arr.len(), 1);
    let turns = arr[0]["turns"].as_array().unwrap();
    // Merged by host-injected continuationRulesOverride!
    assert_eq!(turns.len(), 1);

    // UTF-16 offsets match emoji surrogate pair (😀 = 2 UTF-16 code units).
    let utf16_units: Vec<u16> = prompt_with_emoji.encode_utf16().collect();
    let mentions = turns[0]["skill_mentions"].as_array().unwrap();
    assert_eq!(mentions.len(), 2);
    for (idx, expected) in [(0, "$my-skill"), (1, "/other-skill")] {
        let start = mentions[idx]["char_start"].as_u64().unwrap() as usize;
        let end = mentions[idx]["char_end"].as_u64().unwrap() as usize;
        let actual = String::from_utf16(&utf16_units[start..end]).unwrap();
        assert_eq!(actual, expected);
    }

    // Verify 4-tier budgets
    let parts = turns[0]["parts"].as_array().unwrap();
    let envelope_part = parts
        .iter()
        .find(|p| p["content_card"]["kind"] == "prompt_envelope")
        .unwrap();
    assert!(envelope_part["text"].as_str().unwrap().len() <= 64 * 1024);

    let tool_part = parts
        .iter()
        .find(|p| p["content_card"]["kind"] == "demo.result")
        .unwrap();
    assert!(tool_part["text"].as_str().unwrap().len() <= 24 * 1024);
    assert!(tool_part["metadata_json"]
        .as_str()
        .unwrap()
        .contains(r#""compacted_for_browsing":true"#));

    let plan_part = parts
        .iter()
        .find(|p| p["content_card"]["kind"] == "demo.plan")
        .unwrap();
    assert!(plan_part["text"].as_str().unwrap().len() <= 512 * 1024);

    let answer_part = parts.last().unwrap();
    assert!(answer_part["text"].as_str().unwrap().len() <= 1024 * 1024);
    assert!(answer_part["metadata_json"]
        .as_str()
        .unwrap()
        .contains(r#""truncated":true"#));
}

#[tokio::test]
async fn cleaning_reproject_and_command_projection_run_in_pure_quickjs() {
    let (_clean_tmp, cleaning_dir) = setup_cleaning_dir();

    let payload: ReprojectStoredSessionPayload = serde_json::from_value(json!({
        "id": "s-reproj",
        "adapter_id": "antigravity",
        "workspace_path": "/repo",
        "turns": [{
            "id": "t-0",
            "turn_index": 0,
            "prompt": "Check $tdd flow",
            "response": null,
            "parts": [{
                "id": "p-0",
                "turn_id": "t-0",
                "session_id": "s-reproj",
                "part_index": 0,
                "role": "tool",
                "kind": "tool",
                "text": "Tool: read_file\nAbsolutePath: /repo/src/lib.rs\nStartLine: 5\nEndLine: 15",
                "content_card": { "schema_version": 1, "kind": "antigravity.tool", "renderer": "plain" }
            }]
        }]
    }))
    .expect("build reproject payload");

    let reprojected = run_embedded_reproject_at(&[payload], Some(cleaning_dir.clone()), None)
        .await
        .expect("embedded reproject");
    assert_eq!(reprojected.len(), 1);
    let turn = &reprojected[0].turns[0];
    assert_eq!(
        turn.parts[0].text.as_deref(),
        Some("Read /repo/src/lib.rs#L5-15")
    );
    assert_eq!(turn.parts[0].part_index, 0);
    assert_eq!(turn.skill_mentions[0].slug, "tdd");

    let projections = run_embedded_command_projection_at(
        &[ConversationCommandProjectionPart {
            part_id: "part-1".to_string(),
            command: "printf '=== tests ==='\ncargo test\nfor x in 1 2; do echo $x; done"
                .to_string(),
            command_label: None,
        }],
        Some(cleaning_dir),
    )
    .await
    .expect("embedded command projection");
    assert_eq!(projections.len(), 1);
    assert_eq!(projections[0].nodes.len(), 2);
    assert_eq!(projections[0].nodes[0].command, "cargo test");
    assert_eq!(
        projections[0].nodes[0].command_label.as_deref(),
        Some("tests")
    );
    assert_eq!(
        projections[0].nodes[1].command,
        "for x in 1 2; do echo $x; done"
    );
}

#[tokio::test]
async fn embedded_js_blocks_driver_from_importing_cleaning_internals_and_chains_hooks() {
    let tmp = TempDir::new().unwrap();
    let driver_dir = tmp.path().join("drivers/custom");
    let cleaning_dir = tmp.path().join("cleaning");
    fs::create_dir_all(&driver_dir).unwrap();
    materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();

    // 1. Driver trying to import ../cleaning/pipeline.mjs must be rejected by sandbox.
    fs::write(
        driver_dir.join("escape.mjs"),
        r#"import { cleanSessions } from "../../cleaning/pipeline.mjs";
           export function probe() { return { ok: Boolean(cleanSessions) }; }"#,
    )
    .unwrap();
    let escape_req = EmbeddedJsRequest::for_driver(
        driver_dir.clone(),
        "escape.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        None,
        Duration::from_secs(5),
    );
    let err = run_embedded_js_driver(escape_req, None, None)
        .await
        .expect_err("driver import of cleaning/ must be blocked");
    assert!(
        err.to_string().contains("escapes adapter directory")
            || err.to_string().contains("blocked"),
        "unexpected error: {err}"
    );

    // 2. Hook chain: beforeClean -> cleaning/pipeline.mjs -> afterClean.
    fs::write(
        driver_dir.join("hooked.mjs"),
        r#"
        export function readSession() {
          return {
            sessions: [{
              external_id: "hook-1",
              turns: [{
                turn_index: 0,
                user_text: "hi",
                parts: [{ role: "assistant", kind: "text", text: "raw" }]
              }]
            }],
            skipped_sessions: []
          };
        }
        export function beforeClean(session) {
          session.turns[0].parts.push({ role: "assistant", kind: "text", text: "before" });
          return session;
        }
        export function afterClean(session) {
          session.turns[0].parts.push({ role: "assistant", kind: "text", text: "after" });
          return session;
        }
        "#,
    )
    .unwrap();
    let mut hook_req = EmbeddedJsRequest::for_driver(
        driver_dir,
        "hooked.mjs".to_string(),
        "read_session".to_string(),
        json!({}),
        json!({}),
        None,
        Duration::from_secs(5),
    );
    hook_req.cleaning_dir = Some(cleaning_dir.clone());
    let res = run_embedded_js_driver(hook_req, None, None)
        .await
        .expect("hooked driver read");
    let texts: Vec<&str> = res.sessions[0].turns[0]
        .parts
        .iter()
        .filter_map(|p| p.text.as_deref())
        .collect();
    assert_eq!(texts, vec!["raw", "before", "after"]);

    // 3. Digest changes when any nested cleaning file (07-text-budget.mjs) changes.
    let d1 = cleaning_core_content_digest(&cleaning_dir).unwrap();
    let budget = cleaning_dir.join("passes/07-text-budget.mjs");
    let raw_budget = fs::read_to_string(&budget).unwrap();
    fs::write(&budget, format!("{raw_budget}\n// bump\n")).unwrap();
    let d2 = cleaning_core_content_digest(&cleaning_dir).unwrap();
    assert_ne!(d1, d2);

    // Silence unused import warning if Value is not directly referenced.
    let _: Option<Value> = None;
}
