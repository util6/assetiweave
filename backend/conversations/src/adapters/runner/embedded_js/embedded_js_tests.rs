use super::*;
use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use crate::adapters::runner::types::{ConversationAdapterManifest, ExternalAdapterProgress};
use asset_core::contracts::InfraError;
use rusqlite::Connection;
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

fn write_driver(dir: &Path, code: &str) {
    fs::write(dir.join("driver.mjs"), code).expect("write driver.mjs");
}

fn test_manifest(id: &str) -> ConversationAdapterManifest {
    serde_json::from_value(json!({
        "schema_version": 1,
        "id": id,
        "name": "Test Embedded JS",
        "version": "0.1.0",
        "protocol_version": 1,
        "kind": "driver",
        "raw_session_schema": 1,
        "runtime": { "type": "embedded_js", "entry": "driver.mjs" },
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["sqlite", "directory", "file"],
        "card_contract_version": 1,
        "card_kinds": []
    }))
    .expect("manifest json")
}

fn create_zcode_fixture_db(db_path: &Path) {
    let conn = Connection::open(db_path).expect("create zcode db");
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
        (
            "sess-1",
            "Fix login bug",
            "/Users/dev/my-app",
            1_700_000_010_000i64,
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session (id, title, directory, time_updated) VALUES (?1, ?2, ?3, ?4)",
        (
            "sess-empty",
            "Empty",
            "/Users/dev/my-app",
            1_700_000_005_000i64,
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session (id, title, directory, time_updated) VALUES (?1, ?2, ?3, ?4)",
        (
            "sess-internal",
            "Scratch",
            "/tmp/execution-scratch/probe-1",
            1_700_000_020_000i64,
        ),
    )
    .unwrap();

    conn.execute(
        "INSERT INTO message (id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4)",
        (
            "msg-u1",
            "sess-1",
            1_700_000_001_000i64,
            json!({ "role": "user" }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p-u1",
            "msg-u1",
            "sess-1",
            1_700_000_001_000i64,
            json!({ "type": "text", "text": "Please check cargo test status." }).to_string(),
        ),
    )
    .unwrap();

    conn.execute(
        "INSERT INTO message (id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4)",
        (
            "msg-a1",
            "sess-1",
            1_700_000_002_000i64,
            json!({
                "role": "assistant",
                "modelID": "glm-4.6",
                "providerID": "zcode",
                "tokens": { "input": 120, "output": 45, "reasoning": 10, "cache": { "read": 20, "write": 0 } }
            })
            .to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p-a1-cmd",
            "msg-a1",
            "sess-1",
            1_700_000_002_100i64,
            json!({
                "type": "tool",
                "tool": "bash",
                "callID": "call-1",
                "command": "cargo test",
                "output": "test result: ok.",
                "exit_code": 0
            })
            .to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p-a1-text",
            "msg-a1",
            "sess-1",
            1_700_000_002_200i64,
            json!({ "type": "text", "text": "All tests passed." }).to_string(),
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO part (id, message_id, session_id, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
        (
            "p-a1-ignored",
            "msg-a1",
            "sess-1",
            1_700_000_002_300i64,
            json!({ "type": "text", "text": "secret ignored", "ignored": true }).to_string(),
        ),
    )
    .unwrap();
}

#[tokio::test]
async fn embedded_js_host_sqlite_readonly_blob_and_busy_retry() {
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("sample.sqlite");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT, raw BLOB)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO items (id, label, raw) VALUES (1, 'alpha', ?1)",
            [vec![0x00u8, 0x01, 0x7f, 0xff]],
        )
        .unwrap();
    }

    // Hold a brief EXCLUSIVE transaction in a background thread that commits after 120ms
    // so host.sqlite.query must succeed via busy_timeout retry rather than failing immediately.
    let db_path_lock = db_path.clone();
    let locked_ready = Arc::new(AtomicBool::new(false));
    let ready_clone = locked_ready.clone();
    let locker = std::thread::spawn(move || {
        let conn = Connection::open(&db_path_lock).unwrap();
        conn.execute_batch("BEGIN EXCLUSIVE;").unwrap();
        ready_clone.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(120));
        conn.execute_batch("COMMIT;").unwrap();
    });
    while !locked_ready.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }

    write_driver(
        dir.path(),
        r#"
export function probe(host, ctx) {
  const rows = host.sqlite.query(ctx.manifest_dir + "/sample.sqlite", "SELECT id, label, raw FROM items WHERE label = ?", ["alpha"]);
  if (rows.length !== 1) throw new Error("expected 1 row");
  const blob = rows[0].raw;
  if (!(blob instanceof Uint8Array)) throw new Error("expected native Uint8Array BLOB");
  if (blob.length !== 4 || blob[0] !== 0 || blob[1] !== 1 || blob[2] !== 127 || blob[3] !== 255) {
    throw new Error("unexpected blob bytes: " + Array.from(blob).join(","));
  }
  const rejected = [];
  for (const bad of [
    "INSERT INTO items (id, label) VALUES (2, 'bad')",
    "SELECT 1; DROP TABLE items",
    "PRAGMA journal_mode = WAL",
    "DELETE FROM items"
  ]) {
    try {
      host.sqlite.query(ctx.manifest_dir + "/sample.sqlite", bad, []);
      throw new Error("should have rejected SQL: " + bad);
    } catch (e) {
      rejected.push(String(e));
    }
  }
  const info = host.sqlite.query(ctx.manifest_dir + "/sample.sqlite", "PRAGMA table_info(items)", []);
  if (info.length !== 3) throw new Error("expected 3 columns from PRAGMA table_info");
  return { ok: true, rejected_count: rejected.length };
}
"#,
    );

    let req = EmbeddedJsRequest::for_driver(
        dir.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({ "location": db_path }),
        json!({}),
        Some(test_manifest("sqlite-test")),
        Duration::from_secs(10),
    );
    let res = run_embedded_js_driver(req, None, None)
        .await
        .expect("sqlite probe should pass");
    locker.join().unwrap();
    assert_eq!(res.method, "probe");
}

#[tokio::test]
async fn embedded_js_host_fs_operations_and_boundary_escape_rejection() {
    let allowed = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let secret_file = outside.path().join("secret.txt");
    fs::write(&secret_file, "top-secret").unwrap();

    let hello_file = allowed.path().join("hello.txt");
    fs::write(&hello_file, "hello world").unwrap();

    let array_file = allowed.path().join("items.json");
    fs::write(
        &array_file,
        r#"[{"id":1,"text":"a[b],\"c\""}, {"id":2,"text":"second"}]"#,
    )
    .unwrap();

    let zstd_file = allowed.path().join("sample.zst");
    let compressed = zstd::stream::encode_all(b"zstd payload data".as_slice(), 1).unwrap();
    fs::write(&zstd_file, &compressed).unwrap();

    #[cfg(unix)]
    let escape_link = allowed.path().join("escape_link");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret_file, &escape_link).unwrap();

    let outside_secret = secret_file.to_string_lossy().to_string();
    let script = format!(
        r#"
export function probe(host, ctx) {{
  const root = ctx.manifest_dir;
  if (!host.fs.exists(root + "/hello.txt")) throw new Error("expected hello.txt exists");
  if (host.fs.exists(root + "/missing.txt")) throw new Error("unexpected missing.txt");
  const st = host.fs.stat(root + "/hello.txt");
  if (!st || !st.isFile || st.size !== 11) throw new Error("unexpected stat");
  const entries = host.fs.listDir(root);
  const helloEntry = entries.find((e) => e.name === "hello.txt");
  if (!helloEntry) throw new Error("listDir missing hello.txt");
  if (typeof helloEntry.mtimeMs !== "number" || !Number.isFinite(helloEntry.mtimeMs)) {{
    throw new Error("listDir missing finite mtimeMs: " + JSON.stringify(helloEntry));
  }}
  if (host.fs.readText(root + "/hello.txt") !== "hello world") throw new Error("readText mismatch");
  const bytes = host.fs.readBytes(root + "/hello.txt");
  if (!(bytes instanceof Uint8Array) || bytes.length !== 11) throw new Error("readBytes mismatch");
  const stable = host.fs.readStable(root + "/hello.txt");
  if (stable.text !== "hello world" || !stable.sha256) throw new Error("readStable mismatch");

  const streamed = [];
  host.fs.streamJsonArrayItems(root + "/items.json", (item, idx) => {{
    streamed.push({{ idx, id: item.id, text: item.text }});
  }});
  if (streamed.length !== 2 || streamed[0].id !== 1 || streamed[1].id !== 2) {{
    throw new Error("streamJsonArrayItems mismatch: " + JSON.stringify(streamed));
  }}

  const decFile = host.fs.decompressZstd(root + "/sample.zst");
  const decBytes = host.fs.decompressZstd(host.fs.readBytes(root + "/sample.zst"));
  if (!(decFile instanceof Uint8Array) || decFile.length !== 17 || decBytes.length !== 17) {{
    throw new Error("decompressZstd mismatch");
  }}

  for (const forbidden of [
    {outside_json},
    root + "/../secret.txt",
    root + "/escape_link"
  ]) {{
    try {{
      host.fs.readText(forbidden);
      throw new Error("should have blocked: " + forbidden);
    }} catch (_e) {{
      // expected
    }}
  }}
  return {{ ok: true }};
}}
"#,
        outside_json = serde_json::to_string(&outside_secret).unwrap(),
    );
    write_driver(allowed.path(), &script);

    let req = EmbeddedJsRequest::for_driver(
        allowed.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        Some(test_manifest("fs-test")),
        Duration::from_secs(10),
    );
    run_embedded_js_driver(req, None, None)
        .await
        .expect("fs probe should pass");
}

#[test]
fn embedded_js_proto_wire_decoder_handles_all_supported_types() {
    let mut payload = Vec::new();
    // field 1, wire type 0 (varint = 150 -> 0x96 0x01)
    payload.extend_from_slice(&[0x08, 0x96, 0x01]);
    // field 2, wire type 1 (fixed64 = 0x0102030405060708 LE)
    payload.push(0x11);
    payload.extend_from_slice(&0x0102030405060708u64.to_le_bytes());
    // field 3, wire type 2 (length-delimited = "hi")
    payload.extend_from_slice(&[0x1a, 0x02, b'h', b'i']);
    // field 4, wire type 5 (fixed32 = 42 LE)
    payload.push(0x25);
    payload.extend_from_slice(&42u32.to_le_bytes());

    let decoded = host_proto::decode_proto_wire(&payload).expect("decode valid proto");
    assert_eq!(decoded[&1], vec![host_proto::ProtoFieldValue::Varint(150)]);
    assert_eq!(
        decoded[&2],
        vec![host_proto::ProtoFieldValue::Fixed64(
            0x0102030405060708u64.to_le_bytes()
        )]
    );
    assert_eq!(
        decoded[&3],
        vec![host_proto::ProtoFieldValue::LengthDelimited(b"hi".to_vec())]
    );
    assert_eq!(
        decoded[&4],
        vec![host_proto::ProtoFieldValue::Fixed32(42u32.to_le_bytes())]
    );

    // Unsupported wire type 3 must error.
    assert!(host_proto::decode_proto_wire(&[0x0b]).is_err());
    // Truncated length-delimited must error.
    assert!(host_proto::decode_proto_wire(&[0x1a, 0x05, b'a']).is_err());
}

#[tokio::test]
async fn embedded_js_host_proto_and_util_and_sandbox_isolation() {
    let dir = TempDir::new().unwrap();
    let seen_progress = Arc::new(Mutex::new(Vec::<ExternalAdapterProgress>::new()));
    let progress_ref = seen_progress.clone();
    let listener: ExternalAdapterProgressListener = Arc::new(move |p| {
        progress_ref.lock().unwrap().push(p.clone());
    });

    write_driver(
        dir.path(),
        r#"
export function probe(host) {
  if (typeof process !== "undefined") throw new Error("process must not exist");
  if (typeof require !== "undefined") throw new Error("require must not exist");
  if (typeof eval !== "undefined") throw new Error("eval must not exist");

  const bytes = new Uint8Array([0x08, 0x96, 0x01, 0x1a, 0x02, 0x68, 0x69]);
  const decoded = host.proto.decode(bytes);
  if (decoded["1"][0].type !== 0 || decoded["1"][0].val !== 150) {
    throw new Error("varint mismatch");
  }
  if (decoded["3"][0].type !== 2 || !(decoded["3"][0].bytes instanceof Uint8Array) || decoded["3"][0].bytes.length !== 2) {
    throw new Error("length-delimited mismatch");
  }

  host.progress({ stage: "reading", operation: "test", current: 1, total: 2, path: "a\\b" });
  host.warn("heads up");

  if (host.sha256("abc") !== "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") {
    throw new Error("sha256 string mismatch");
  }
  if (host.sha256(new Uint8Array([97, 98, 99])) !== "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad") {
    throw new Error("sha256 bytes mismatch");
  }
  if (host.path.normalize("/a/b/../c/./d") !== "/a/c/d") {
    throw new Error("normalize mismatch");
  }
  if (host.path.isInternalExecutionPath("/users/dev/probe")) {
    throw new Error("bare probe dir must not be flagged");
  }
  if (!host.path.isInternalExecutionPath("/tmp/probe/run-1")) {
    throw new Error("probe child path must be flagged");
  }
  if (!host.path.isInternalExecutionPath("/tmp/execution-scratch/x")) {
    throw new Error("execution-scratch must be flagged");
  }
  const expanded = host.path.expandHome("~/foo");
  if (expanded.startsWith("~")) {
    throw new Error("expandHome should expand ~");
  }
  const portable = host.path.toPortable(expanded);
  if (!portable) {
    throw new Error("toPortable should return non-empty string");
  }
  return { ok: true };
}
"#,
    );

    let req = EmbeddedJsRequest::for_driver(
        dir.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        Some(test_manifest("util-test")),
        Duration::from_secs(10),
    );
    let res = run_embedded_js_driver(req, None, Some(listener))
        .await
        .expect("util/sandbox probe should pass");
    assert_eq!(res.warnings, vec!["heads up".to_string()]);
    let prog = seen_progress.lock().unwrap();
    assert_eq!(prog.len(), 1);
    assert_eq!(prog[0].path.as_deref(), Some("a/b"));
}

#[tokio::test]
async fn embedded_js_sandbox_blocks_node_and_escape_imports() {
    let dir = TempDir::new().unwrap();
    write_driver(
        dir.path(),
        r#"
import { readFileSync } from "node:fs";
export function probe() { return { ok: Boolean(readFileSync) }; }
"#,
    );
    let req = EmbeddedJsRequest::for_driver(
        dir.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        Some(test_manifest("node-import")),
        Duration::from_secs(5),
    );
    let err = run_embedded_js_driver(req, None, None)
        .await
        .expect_err("node:fs import must be blocked");
    assert!(
        err.to_string().contains("blocked by sandbox"),
        "unexpected error: {err}"
    );
}

#[tokio::test]
async fn embedded_js_timeout_and_cancellation_interrupt_infinite_loop() {
    let dir = TempDir::new().unwrap();
    write_driver(
        dir.path(),
        r#"
export function probe() {
  while (true) {}
}
"#,
    );

    // 1. Timeout interruption
    let req_timeout = EmbeddedJsRequest::for_driver(
        dir.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        Some(test_manifest("timeout-test")),
        Duration::from_millis(120),
    );
    let started = Instant::now();
    let err = run_embedded_js_driver(req_timeout, None, None)
        .await
        .expect_err("infinite loop must time out");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timeout took too long: {:?}",
        started.elapsed()
    );
    assert!(
        err.to_string().contains("timed out"),
        "unexpected timeout error: {err}"
    );

    // 2. CancellationToken interruption
    let token = CancellationToken::new();
    let cancel_trigger = token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel_trigger.cancel();
    });
    let req_cancel = EmbeddedJsRequest::for_driver(
        dir.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        Some(test_manifest("cancel-test")),
        Duration::from_secs(10),
    );
    let started = Instant::now();
    let err = run_embedded_js_driver(req_cancel, Some(&token), None)
        .await
        .expect_err("infinite loop must cancel");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancel took too long: {:?}",
        started.elapsed()
    );
    assert!(
        matches!(err, InfraError::Cancelled(_)),
        "expected InfraError::Cancelled, got: {err:?}"
    );
}

#[tokio::test]
async fn embedded_js_streams_100mib_jsonl_within_128mib_memory_limit() {
    let dir = TempDir::new().unwrap();
    let log_path = dir.path().join("huge.jsonl");

    // Write ~100 MiB of JSONL records directly from Rust (streaming, minimal RAM).
    let payload_chunk = "x".repeat(480);
    let sample_line = format!(r#"{{"role":"assistant","text":"{payload_chunk}"}}"#);
    let line_bytes = sample_line.len() + 1;
    let target_bytes = 100 * 1024 * 1024;
    let expected_lines = (target_bytes / line_bytes) + 1;
    {
        let file = fs::File::create(&log_path).unwrap();
        let mut writer = std::io::BufWriter::with_capacity(256 * 1024, file);
        for _ in 0..expected_lines {
            writer.write_all(sample_line.as_bytes()).unwrap();
            writer.write_all(b"\n").unwrap();
        }
        writer.flush().unwrap();
    }
    let actual_size = fs::metadata(&log_path).unwrap().len();
    assert!(actual_size >= 100 * 1024 * 1024);

    write_driver(
        dir.path(),
        &format!(
            r#"
export function probe(host, ctx) {{
  let count = 0;
  let totalTextLen = 0;
  host.fs.forEachJsonlLine(ctx.manifest_dir + "/huge.jsonl", (line) => {{
    const obj = JSON.parse(line);
    count += 1;
    totalTextLen += obj.text.length;
  }});
  if (count !== {expected_lines}) {{
    throw new Error("line count mismatch: " + count + " != {expected_lines}");
  }}
  if (totalTextLen !== {expected_lines} * 480) {{
    throw new Error("text length mismatch");
  }}
  return {{ ok: true, count }};
}}
"#
        ),
    );

    let mut req = EmbeddedJsRequest::for_driver(
        dir.path().to_path_buf(),
        "driver.mjs".to_string(),
        "probe".to_string(),
        json!({}),
        json!({}),
        Some(test_manifest("jsonl-100m")),
        Duration::from_secs(60),
    );
    req.memory_limit_bytes = DEFAULT_MEMORY_LIMIT_BYTES; // 128 MiB
    run_embedded_js_driver(req, None, None)
        .await
        .expect("100 MiB JSONL streaming must stay within 128 MiB limit");
}

#[tokio::test]
async fn embedded_js_zcode_driver_probe_list_and_read_session() {
    let fixture_dir = TempDir::new().unwrap();
    let db_path = fixture_dir.path().join("db.sqlite");
    create_zcode_fixture_db(&db_path);

    let driver_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../builtin-assets/adapters/drivers/zcode");
    let manifest_text =
        fs::read_to_string(driver_dir.join("conversation-adapter.json")).expect("read manifest");
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&manifest_text).expect("parse manifest");

    // probe
    let probe_res = run_embedded_js_driver(
        EmbeddedJsRequest::for_driver(
            driver_dir.clone(),
            "driver.mjs".to_string(),
            "probe".to_string(),
            json!({}),
            json!({}),
            Some(manifest.clone()),
            Duration::from_secs(10),
        ),
        None,
        None,
    )
    .await
    .expect("zcode probe");
    assert_eq!(probe_res.method, "probe");

    // list_sessions
    let list_res = run_embedded_js_driver(
        EmbeddedJsRequest::for_driver(
            driver_dir.clone(),
            "driver.mjs".to_string(),
            "list_sessions".to_string(),
            json!({ "location": db_path }),
            json!({}),
            Some(manifest.clone()),
            Duration::from_secs(10),
        ),
        None,
        None,
    )
    .await
    .expect("zcode list_sessions");
    assert!(list_res.snapshot_complete);
    let ids: Vec<&str> = list_res
        .session_descriptors
        .iter()
        .map(|d| d.external_id.as_str())
        .collect();
    assert_eq!(ids, vec!["sess-1", "sess-empty"]);

    // read_session
    let read_res = run_embedded_js_driver(
        EmbeddedJsRequest::for_driver(
            driver_dir,
            "driver.mjs".to_string(),
            "read_session".to_string(),
            json!({ "location": db_path }),
            json!({ "session_id": null }),
            Some(manifest),
            Duration::from_secs(10),
        ),
        None,
        None,
    )
    .await
    .expect("zcode read_session");
    assert_eq!(read_res.sessions.len(), 1);
    assert_eq!(read_res.skipped_sessions.len(), 1);
    assert_eq!(read_res.skipped_sessions[0].external_id, "sess-empty");
    let session = &read_res.sessions[0];
    assert_eq!(session.external_id, "sess-1");
    assert_eq!(session.turns.len(), 1);
    assert_eq!(session.turns[0].prompt, "Please check cargo test status.");
    assert_eq!(session.turns[0].model.as_deref(), Some("glm-4.6"));
    let usage = session.turns[0].usage.as_ref().expect("turn usage");
    assert_eq!(usage.input_tokens, 120);
    assert_eq!(usage.output_tokens, 45);
    // Paired successful shell result is emptied and pruned by shared cleaning pass 04.
    assert_eq!(session.turns[0].parts.len(), 2);
    assert_eq!(
        session.turns[0].parts[0].command.as_deref(),
        Some("cargo test")
    );
    assert_eq!(
        session.turns[0].parts[1].text.as_deref(),
        Some("All tests passed.")
    );
}

#[tokio::test]
async fn host_fs_for_each_jsonl_line_streams_zst_over_64mib_and_supports_early_stop() {
    use std::io::Write;

    let root = std::env::temp_dir().join(format!("aiw-zst-stream-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let zst_path = root.join("large.jsonl.zst");

    // Compress ~70 MiB of repetitive JSONL lines (compresses down to a few hundred KB on disk).
    let line = format!("{{\"msg\":\"{}\"}}\n", "a".repeat(1000));
    let target_lines = 70_000usize;
    {
        let file = fs::File::create(&zst_path).unwrap();
        let mut encoder = zstd::stream::Encoder::new(file, 1).unwrap();
        for _ in 0..target_lines {
            encoder.write_all(line.as_bytes()).unwrap();
        }
        encoder.finish().unwrap();
    }

    let driver_dir = root.join("driver");
    fs::create_dir_all(&driver_dir).unwrap();
    fs::write(
        driver_dir.join("driver.mjs"),
        r#"
export function probe(host, _ctx) {
  return { ok: true };
}
export function listSessions(host, source) {
  let count = 0;
  let early = 0;
  host.fs.forEachJsonlLine(source.location, (line) => {
    early += 1;
    return early < 5 ? true : false;
  });
  host.fs.forEachJsonlLine(source.location, (_line) => {
    count += 1;
  });
  if (early !== 5) throw new Error(`expected early=5, got ${early}`);
  if (count !== 70000) throw new Error(`expected count=70000, got ${count}`);
  return { snapshot_complete: true, descriptors: [] };
}
"#,
    )
    .unwrap();

    let cleaning_dir = root.join("cleaning");
    cleaning_runtime::materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let mut req = EmbeddedJsRequest::for_driver(
        driver_dir,
        "driver.mjs".to_string(),
        "list_sessions".to_string(),
        json!({ "location": zst_path }),
        json!({}),
        Some(test_manifest("zst-test")),
        Duration::from_secs(30),
    );
    req.cleaning_dir = Some(cleaning_dir);
    let res = run_embedded_js_driver(req, None, None)
        .await
        .expect("streaming >64 MiB zst must succeed");
    assert!(res.snapshot_complete);

    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn host_sqlite_for_each_row_supports_early_stop_and_reentrant_query_plus_util_primitives() {
    let root = std::env::temp_dir().join(format!("aiw-sqlite-stream-{}", uuid::Uuid::new_v4()));
    let repo_dir = root.join("my-repo");
    let nested_dir = repo_dir.join("a/b/c");
    fs::create_dir_all(&nested_dir).unwrap();
    fs::create_dir_all(repo_dir.join(".git")).unwrap();

    let db_path = root.join("test.sqlite");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, val TEXT);
             INSERT INTO items (id, val) VALUES (1,'a'),(2,'b'),(3,'c'),(4,'d'),(5,'e');",
        )
        .unwrap();
    }

    let driver_dir = root.join("driver");
    fs::create_dir_all(&driver_dir).unwrap();
    fs::write(
        driver_dir.join("driver.mjs"),
        r#"
export function probe() { return { ok: true }; }
export function listSessions(host, source) {
  const db = source.config.db;
  const nested = source.config.nested;
  const seen = [];
  host.sqlite.forEachRow(db, "SELECT id, val FROM items ORDER BY id ASC", (row) => {
    const check = host.sqlite.query(db, "SELECT val FROM items WHERE id = ?", [row.id]);
    seen.push(`${row.id}:${check[0].val}`);
    if (seen.length === 3) return false;
  });
  if (seen.join(",") !== "1:a,2:b,3:c") {
    throw new Error(`unexpected seen=${seen.join(",")}`);
  }
  const gitRoot = host.path.findGitRoot(nested);
  if (!gitRoot || !gitRoot.endsWith("/my-repo")) {
    throw new Error(`unexpected gitRoot=${gitRoot}`);
  }
  const decoded = host.utf8.decode(new Uint8Array([0x4f, 0x4b, 0x20, 0xe4, 0xb8, 0xad]));
  if (decoded !== "OK 中") {
    throw new Error(`unexpected utf8 decode=${decoded}`);
  }
  return { snapshot_complete: true, descriptors: [] };
}
"#,
    )
    .unwrap();

    let cleaning_dir = root.join("cleaning");
    cleaning_runtime::materialize_cleaning_runtime_scripts_at(&cleaning_dir).unwrap();
    let mut req = EmbeddedJsRequest::for_driver(
        driver_dir,
        "driver.mjs".to_string(),
        "list_sessions".to_string(),
        json!({
            "location": root,
            "config": { "db": db_path, "nested": nested_dir }
        }),
        json!({}),
        Some(test_manifest("sqlite-util-test")),
        Duration::from_secs(10),
    );
    req.cleaning_dir = Some(cleaning_dir);
    let res = run_embedded_js_driver(req, None, None)
        .await
        .expect("sqlite forEachRow re-entrancy + findGitRoot + utf8.decode must pass");
    assert!(res.snapshot_complete);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn resolve_cleaning_root_for_driver_falls_back_to_repo_sibling_and_prefers_explicit() {
    let repo_driver = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../builtin-assets/adapters/drivers/zcode");
    let expected_cleaning = fs::canonicalize(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../builtin-assets/adapters/cleaning"),
    )
    .unwrap();
    let has_env_home = std::env::var_os("ASSETIWEAVE_HOME").is_some_and(|v| !v.is_empty())
        || std::env::var_os("ASSETIWEAVE_DB_PATH").is_some_and(|v| !v.is_empty());
    let resolved = resolve_cleaning_root_for_driver(None, Some(&repo_driver))
        .expect("should resolve cleaning directory both with and without ASSETIWEAVE_HOME");
    if has_env_home {
        let managed = fs::canonicalize(cleaning_runtime::cleaning_runtime_dir().unwrap()).unwrap();
        assert_eq!(resolved, managed);
    } else {
        assert_eq!(resolved, expected_cleaning);
    }

    let explicit_tmp = TempDir::new().unwrap();
    let explicit_canon = fs::canonicalize(explicit_tmp.path()).unwrap();
    let resolved_explicit =
        resolve_cleaning_root_for_driver(Some(explicit_tmp.path()), Some(&repo_driver))
            .expect("explicit cleaning_dir should win");
    assert_eq!(resolved_explicit, explicit_canon);
}
