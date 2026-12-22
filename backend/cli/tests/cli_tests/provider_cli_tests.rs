//! `aiwc provider` 端到端集成测试（#381）。
//!
//! 全程使用隔离的 `HOME` / `ASSETIWEAVE_HOME` / `ASSETIWEAVE_DB_PATH`，并通过
//! `ASSETIWEAVE_ACP_MARKET_SOURCE` 指向本地 loopback Mock Registry：
//! 1. `market list`（table / json / `--offline`）与 `market inspect`
//! 2. `install --dry-run` -> `install --yes --preview-token` -> `list` -> `inspect` -> `check` -> `models`
//! 3. 注册表版本递增后 `upgrade --yes`
//! 4. `disable` / `enable` + `uninstall` 活跃实例守卫与卸载
//! 5. 跨进程 `control_plane.sqlite` 只读连接观测 `PRAGMA data_version` 门铃递增
//! 6. `aiwc provider --help-all` 暴露 `install/upgrade --version` 与 `market list/inspect` affordance

use assert_cmd::Command;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions, Row};
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const AGENT_ID: &str = "mock-acp";

struct MockRegistryState {
    registry_body: Vec<u8>,
    etag: String,
    artifacts: Vec<(String, Vec<u8>)>,
}

struct MockRegistryServer {
    addr: std::net::SocketAddr,
    state: Arc<Mutex<MockRegistryState>>,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockRegistryServer {
    fn start(artifact_name: &str, artifact_bytes: Vec<u8>, version: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let registry_url = format!("http://{addr}/{artifact_name}");
        let body = build_registry_json(version, &registry_url, &artifact_bytes);
        let state = Arc::new(Mutex::new(MockRegistryState {
            registry_body: body,
            etag: format!("\"v-{version}\""),
            artifacts: vec![(format!("/{artifact_name}"), artifact_bytes)],
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let state_bg = Arc::clone(&state);
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        serve_one(&mut stream, &state_bg);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            addr,
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}/{path}", self.addr)
    }

    fn publish_version(&self, artifact_name: &str, artifact_bytes: Vec<u8>, version: &str) {
        let artifact_url = self.url(artifact_name);
        let body = build_registry_json(version, &artifact_url, &artifact_bytes);
        let mut guard = self.state.lock().expect("lock");
        guard.registry_body = body;
        guard.etag = format!("\"v-{version}\"");
        guard
            .artifacts
            .push((format!("/{artifact_name}"), artifact_bytes));
    }
}

impl Drop for MockRegistryServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn serve_one(stream: &mut std::net::TcpStream, state: &Arc<Mutex<MockRegistryState>>) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let Ok(read) = stream.read(&mut chunk) else {
            return;
        };
        if read == 0 {
            return;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|w| w == b"\r\n\r\n") || buffer.len() > 64 * 1024 {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.split("\r\n");
    let path = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();
    let mut if_none_match = None;
    for line in lines {
        if let Some((name, val)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("if-none-match") {
                if_none_match = Some(val.trim().to_string());
            }
        }
    }

    let reply = {
        let guard = state.lock().expect("lock");
        if path == "/registry.json" {
            if if_none_match.as_deref() == Some(guard.etag.as_str()) {
                b"HTTP/1.1 304 Not Modified\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec()
            } else {
                http_ok(&guard.registry_body, Some(&guard.etag))
            }
        } else if let Some((_, bytes)) = guard.artifacts.iter().rfind(|(p, _)| *p == path) {
            http_ok(bytes, None)
        } else {
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
        }
    };

    let _ = stream.write_all(&reply);
    let _ = stream.flush();
}

fn http_ok(body: &[u8], etag: Option<&str>) -> Vec<u8> {
    let mut head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(etag) = etag {
        head.push_str(&format!("ETag: {etag}\r\n"));
    }
    head.push_str("\r\n");
    let mut out = head.into_bytes();
    out.extend_from_slice(body);
    out
}

fn zip_executable(rel_path: &str, script: &[u8]) -> Vec<u8> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut buffer);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o755);
        writer.start_file(rel_path, options).expect("zip start");
        writer.write_all(script).expect("zip write");
        writer.finish().expect("zip finish");
    }
    buffer.into_inner()
}

/// The marketplace fixture has to speak real ACP.
///
/// `provider check` performs an honest handshake (`initialize` + `session/new`) so a stub
/// that only echoes can never reach `ready`. Reuse the engine fixture instead of keeping a
/// second, hand-rolled protocol implementation in the CLI tests.
fn fake_acp_agent_script(version: &str) -> Vec<u8> {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../agent_engine/test-fixtures/fake-acp-agent.mjs");
    let body = std::fs::read_to_string(&fixture).unwrap_or_else(|error| {
        panic!(
            "cannot read the fake ACP agent at {}: {error}",
            fixture.display()
        )
    });
    let versioned = body.replace(
        r#"agentInfo: { name: "assetiweave-fake-acp", version: "1" }"#,
        &format!(r#"agentInfo: {{ name: "assetiweave-fake-acp", version: "{version}" }}"#),
    );
    let mut script = b"#!/usr/bin/env node\n".to_vec();
    script.extend_from_slice(versioned.as_bytes());
    script
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn build_registry_json(version: &str, artifact_url: &str, artifact_bytes: &[u8]) -> Vec<u8> {
    let platform = agent_providers::acp_market::platform_key();
    let sha = sha256_hex(artifact_bytes);
    serde_json::to_vec(&serde_json::json!({
        "version": "1.0.0",
        "agents": [
            {
                "id": AGENT_ID,
                "name": "Mock ACP Agent",
                "version": version,
                "description": "Isolated loopback mock ACP runtime",
                "distribution": {
                    "binary": {
                        platform: {
                            "archive": artifact_url,
                            "cmd": "./bin/mock-acp",
                            "sha256": sha,
                            "size": artifact_bytes.len(),
                            "args": ["--acp"]
                        }
                    }
                }
            }
        ]
    }))
    .expect("serialize registry")
}

fn run_aiwc(home: &Path, market_url: &str, args: &[&str]) -> std::process::Output {
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary");
    cmd.env("HOME", home)
        .env("ASSETIWEAVE_HOME", home)
        .env("ASSETIWEAVE_DB_PATH", home.join("app.db"))
        .env("ASSETIWEAVE_ACP_MARKET_SOURCE", market_url)
        .args(args)
        .output()
        .expect("run aiwc")
}

fn run_json_ok(home: &Path, market_url: &str, args: &[&str]) -> Value {
    let mut full = Vec::from(args);
    full.extend_from_slice(&["--format", "json"]);
    let output = run_aiwc(home, market_url, &full);
    assert!(
        output.status.success(),
        "aiwc {:?} failed:\nstdout: {}\nstderr: {}",
        full,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope: Value = serde_json::from_slice(&output.stdout).expect("valid json envelope");
    assert_eq!(envelope["ok"], true, "unexpected envelope: {envelope}");
    envelope["data"].clone()
}

fn run_json_err(home: &Path, market_url: &str, args: &[&str]) -> Value {
    let mut full = Vec::from(args);
    full.extend_from_slice(&["--format", "json"]);
    let output = run_aiwc(home, market_url, &full);
    assert!(
        !output.status.success(),
        "aiwc {:?} unexpectedly succeeded:\n{}",
        full,
        String::from_utf8_lossy(&output.stdout)
    );
    let envelope: Value = serde_json::from_slice(&output.stdout).expect("valid json error");
    assert_eq!(envelope["ok"], false, "unexpected envelope: {envelope}");
    envelope["error"].clone()
}

#[test]
fn help_all_exposes_version_options_and_market_affordances() {
    let temp = tempfile::tempdir().expect("tempdir");
    let output = run_aiwc(
        temp.path(),
        "http://127.0.0.1:9/registry.json",
        &["provider", "--help-all"],
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8");
    assert!(stdout.contains("# aiwc provider"), "{stdout}");
    assert!(stdout.contains("## `aiwc provider market list`"));
    assert!(stdout.contains("## `aiwc provider market inspect`"));
    assert!(stdout.contains("--version <VERSION>"));
    assert!(
        !temp.path().join("control_plane.sqlite").exists(),
        "--help-all must stay zero-side-effect"
    );

    let json = run_json_ok(
        temp.path(),
        "http://127.0.0.1:9/registry.json",
        &["provider", "install", "--help-all"],
    );
    let options = json["command"]["human_options"]
        .as_array()
        .expect("human_options");
    assert!(
        options.iter().any(|opt| opt["long"] == "--version"),
        "install --version must appear in --help-all JSON: {json}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn end_to_end_provider_lifecycle_and_doorbell() {
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path();

    let zip_v1 = zip_executable("bin/mock-acp", &fake_acp_agent_script("1.0.0"));
    let server = MockRegistryServer::start("mock-acp-1.0.0.zip", zip_v1, "1.0.0");
    let market_url = server.url("registry.json");

    // 1. Offline cache missing before first fetch
    let missing_cache = run_json_err(
        home,
        &market_url,
        &["provider", "market", "list", "--offline"],
    );
    assert_eq!(missing_cache["code"], "MARKET_CACHE_MISSING");

    // 2. Market list (table + json) populates cache, then --offline serves cached_offline
    let table_out = run_aiwc(home, &market_url, &["provider", "market", "list"]);
    assert!(table_out.status.success());
    let table_text = String::from_utf8_lossy(&table_out.stdout);
    assert!(table_text.contains(AGENT_ID), "{table_text}");

    let offline_list = run_json_ok(
        home,
        &market_url,
        &["provider", "market", "list", "--offline"],
    );
    assert_eq!(offline_list["source"], "cached_offline");
    assert_eq!(offline_list["offline"], true);
    // The five core native engines always lead the catalog, so look the
    // registry agent up by id instead of by position.
    let offline_entry = offline_list["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .find(|entry| entry["id"] == AGENT_ID)
        .unwrap_or_else(|| panic!("{AGENT_ID} entry missing: {offline_list}"));
    assert_eq!(offline_entry["id"], AGENT_ID);

    let inspected_market = run_json_ok(
        home,
        &market_url,
        &["provider", "market", "inspect", AGENT_ID],
    );
    assert_eq!(inspected_market["entry"]["id"], AGENT_ID);
    assert_eq!(inspected_market["entry"]["version"], "1.0.0");

    // 3. Install dry-run preview -> install --yes --preview-token -> list -> inspect -> check -> models
    let dry_run = run_json_ok(
        home,
        &market_url,
        &["provider", "install", AGENT_ID, "--dry-run"],
    );
    assert_eq!(dry_run["dryRun"], true);
    assert_eq!(dry_run["applied"], false);
    let token = dry_run["previewToken"]
        .as_str()
        .expect("previewToken")
        .to_string();

    let wrong_tok = run_json_err(
        home,
        &market_url,
        &[
            "provider",
            "install",
            AGENT_ID,
            "--yes",
            "--preview-token",
            "0000000000000000",
        ],
    );
    assert_eq!(wrong_tok["code"], "PREVIEW_MISMATCH");

    let installed = run_json_ok(
        home,
        &market_url,
        &[
            "provider",
            "install",
            AGENT_ID,
            "--yes",
            "--preview-token",
            &token,
        ],
    );
    assert_eq!(installed["applied"], true);
    assert_eq!(installed["runtime"]["version"], "1.0.0");

    let list_before_probe = run_json_ok(home, &market_url, &["provider", "list"]);
    let listed_row = list_before_probe["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .find(|row| row["id"] == AGENT_ID)
        .expect("installed mock-acp row");
    assert_eq!(listed_row["kind"], "acp");
    assert_eq!(listed_row["status"], "installed");
    assert_eq!(listed_row["enabled"], true);

    let detail = run_json_ok(home, &market_url, &["provider", "inspect", AGENT_ID]);
    assert_eq!(detail["installed"], true);
    assert_eq!(detail["status"], "installed");
    assert_eq!(detail["runtime"]["version"], "1.0.0");

    let checked = run_json_ok(home, &market_url, &["provider", "check", AGENT_ID]);
    assert_eq!(checked["mode"], "active");
    assert_eq!(checked["checked"], 1);
    assert_eq!(checked["healthy"], 1);
    assert_eq!(checked["items"][0]["status"], "ready");

    let models = run_json_ok(home, &market_url, &["provider", "models", AGENT_ID]);
    assert_eq!(models["source"], "cache");
    assert_eq!(models["id"], AGENT_ID);

    // 4. Upgrade to 1.1.0
    let zip_v2 = zip_executable("bin/mock-acp", &fake_acp_agent_script("1.1.0"));
    server.publish_version("mock-acp-1.1.0.zip", zip_v2, "1.1.0");
    let upgraded = run_json_ok(
        home,
        &market_url,
        &["provider", "upgrade", AGENT_ID, "--yes"],
    );
    assert_eq!(upgraded["action"], "upgrade");
    assert_eq!(upgraded["applied"], true);
    assert_eq!(upgraded["runtime"]["version"], "1.1.0");

    // 5. Uninstall blocked while instance is enabled; cross-process doorbell advances on disable
    let blocked = run_json_err(
        home,
        &market_url,
        &["provider", "uninstall", AGENT_ID, "--yes"],
    );
    assert_eq!(blocked["code"], "RUNTIME_IN_USE");

    let cp_db = home.join("control_plane.sqlite");
    assert!(cp_db.exists(), "control_plane.sqlite must exist");
    let mut ro_conn = SqliteConnectOptions::new()
        .filename(&cp_db)
        .read_only(true)
        .connect()
        .await
        .expect("open read-only sqlite connection");
    let v_before: i64 = sqlx::query("PRAGMA data_version")
        .fetch_one(&mut ro_conn)
        .await
        .expect("pragma before")
        .get(0);

    let home_buf = home.to_path_buf();
    let market_buf = market_url.clone();
    let disabled = tokio::task::spawn_blocking(move || {
        run_json_ok(&home_buf, &market_buf, &["provider", "disable", AGENT_ID])
    })
    .await
    .expect("spawn_blocking");
    assert_eq!(disabled["enabled"], false);
    assert_eq!(disabled["status"], "disabled");

    let v_after: i64 = sqlx::query("PRAGMA data_version")
        .fetch_one(&mut ro_conn)
        .await
        .expect("pragma after")
        .get(0);
    assert!(
        v_after > v_before,
        "cross-process write must advance PRAGMA data_version ({v_before} -> {v_after})"
    );
    drop(ro_conn);

    // Re-enable -> disable -> uninstall succeeds once disabled
    let re_enabled = run_json_ok(home, &market_url, &["provider", "enable", AGENT_ID]);
    assert_eq!(re_enabled["enabled"], true);

    let disabled_again = run_json_ok(home, &market_url, &["provider", "disable", AGENT_ID]);
    assert_eq!(disabled_again["enabled"], false);

    let uninstalled = run_json_ok(
        home,
        &market_url,
        &["provider", "uninstall", AGENT_ID, "--yes"],
    );
    assert_eq!(uninstalled["applied"], true);
    assert_eq!(uninstalled["enabledInstances"], 0);

    let after_uninstall = run_json_ok(home, &market_url, &["provider", "list"]);
    let row_after = after_uninstall["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .find(|row| row["id"] == AGENT_ID)
        .expect("instance row remains after uninstall");
    assert_eq!(row_after["enabled"], false);
    assert_eq!(row_after["status"], "disabled");
    assert!(row_after["runtime"].is_null());
}
