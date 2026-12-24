//! Hermetic real-binary E2E test for OpenAI-family `DirectHttp` + `aiwc ai run`.
//!
//! Uses an isolated temp `ASSETIWEAVE_HOME` and a loopback mock OpenAI HTTP server (never touches
//! `~/.assetiweave` or external networks).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use agent_contracts::{
    admission_for_purpose, AgentExecutionPurpose, CapabilityProbeState, InferenceWireApi,
    ProviderInstanceId,
};
use agent_engine::drivers::direct_http::DirectHttpDriver;
use agent_providers::{
    ControlPlanePaths, DirectHttpInstanceRequest, ProviderService, ProviderServiceOptions,
};
use assert_cmd::Command;
use serde_json::{json, Value};

const TEST_API_KEY: &str = "sk-e2e-test-key";

struct MockOpenAiServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl MockOpenAiServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = listener.local_addr().expect("local addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        serve_openai_request(&mut stream);
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url: format!("http://{addr}/v1"),
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for MockOpenAiServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn read_http_request(stream: &mut std::net::TcpStream) -> (String, String) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).expect("read request");
        if n == 0 {
            return (String::new(), String::new());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
    }
    let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let content_length: usize = headers
        .lines()
        .find_map(|line| {
            let (k, v) = line.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_length {
        let n = stream.read(&mut chunk).expect("read body");
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&buf[header_end..]).to_string();
    (headers, body)
}

fn serve_openai_request(stream: &mut std::net::TcpStream) {
    let (headers, _body) = read_http_request(stream);
    let request_line = headers.lines().next().unwrap_or_default();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();

    let (content_type, body) = match (method, path) {
        ("GET", "/v1/models") => (
            "application/json",
            json!({
                "object": "list",
                "data": [
                    { "id": "mock-chat-model" },
                    { "id": "mock-resp-model" }
                ]
            })
            .to_string(),
        ),
        ("POST", "/v1/chat/completions") => (
            "text/event-stream",
            concat!(
                "data: {\"model\":\"mock-chat-model\",\"choices\":[{\"delta\":{\"content\":\"Hello \"}}]}\n\n",
                "data: {\"model\":\"mock-chat-model\",\"choices\":[{\"delta\":{\"content\":\"Chat!\"},\"finish_reason\":\"stop\"}]}\n\n",
                "data: {\"model\":\"mock-chat-model\",\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5}}\n\n",
                "data: [DONE]\n\n"
            )
            .to_string(),
        ),
        ("POST", "/v1/responses") => (
            "text/event-stream",
            concat!(
                "event: response.output_text.delta\n",
                "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hello Responses!\"}\n\n",
                "event: response.completed\n",
                "data: {\"type\":\"response.completed\",\"response\":{\"model\":\"mock-resp-model\",\"status\":\"completed\",\"usage\":{\"input_tokens\":9,\"output_tokens\":4}}}\n\n"
            )
            .to_string(),
        ),
        _ => (
            "application/json",
            json!({ "error": { "message": format!("unexpected {method} {path}") } }).to_string(),
        ),
    };

    let status = if content_type == "application/json" && body.contains("unexpected ") {
        "404 Not Found"
    } else {
        "200 OK"
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn aiwc_isolated(home: &Path, app_home: &Path, db_path: &Path) -> Command {
    let mut cmd = Command::cargo_bin("aiwc").expect("aiwc binary built");
    for key in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ] {
        cmd.env_remove(key);
    }
    cmd.env("NO_PROXY", "127.0.0.1,localhost")
        .env("HOME", home)
        .env("ASSETIWEAVE_HOME", app_home)
        .env("ASSETIWEAVE_DB_PATH", db_path);
    cmd
}

#[tokio::test(flavor = "multi_thread")]
async fn direct_http_chat_and_responses_e2e_via_real_aiwc_binary() {
    let server = MockOpenAiServer::start();
    let temp = tempfile::tempdir().expect("tempdir");
    let home = temp.path();
    let app_home = home.join(".assetiweave");
    let db_path = app_home.join("app.db");
    let paths = ControlPlanePaths::rooted_at(&app_home);

    // Seed two first-class DirectHttp instances through ProviderService.
    let service = ProviderService::open(ProviderServiceOptions {
        paths: Some(paths.clone()),
        ..ProviderServiceOptions::default()
    })
    .await
    .expect("open control plane");
    service.register_adapter(Arc::new(DirectHttpDriver::new()));

    let chat_id = ProviderInstanceId::parse("openai-chat").expect("chat id");
    let resp_id = ProviderInstanceId::parse("openai-resp").expect("resp id");
    service
        .create_direct_http_instance(DirectHttpInstanceRequest {
            instance_id: chat_id.clone(),
            display_name: Some("Mock OpenAI Chat".to_string()),
            base_url: Some(server.base_url.clone()),
            wire_api: InferenceWireApi::OpenAiChatCompletions,
            api_key: Some(TEST_API_KEY.to_string()),
            default_model: Some("mock-chat-model".to_string()),
        })
        .await
        .expect("create chat instance");
    service
        .create_direct_http_instance(DirectHttpInstanceRequest {
            instance_id: resp_id.clone(),
            display_name: Some("Mock OpenAI Responses".to_string()),
            base_url: Some(server.base_url.clone()),
            wire_api: InferenceWireApi::OpenAiResponses,
            api_key: Some(TEST_API_KEY.to_string()),
            default_model: Some("mock-resp-model".to_string()),
        })
        .await
        .expect("create responses instance");

    // Verify API key is kept strictly out of control_plane.sqlite and stored in 0600 env.json.
    let db_bytes = std::fs::read(&paths.database_path).expect("read control_plane.sqlite");
    assert!(
        !db_bytes
            .windows(TEST_API_KEY.len())
            .any(|w| w == TEST_API_KEY.as_bytes()),
        "API key must never appear in control_plane.sqlite"
    );
    let env_path = paths.credentials_dir.join("openai-chat.env.json");
    let env_text = std::fs::read_to_string(&env_path).expect("read env secrets");
    assert!(env_text.contains(TEST_API_KEY));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&env_path)
            .expect("env metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "env secret file must be 0600");
    }
    drop(service);

    // Initialize main DB and actively probe both instances against loopback /v1/models.
    let home_owned = home.to_path_buf();
    let app_home_owned = app_home.clone();
    let db_path_owned = db_path.clone();
    tokio::task::spawn_blocking(move || {
        aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["doctor", "--format", "json"])
            .assert()
            .success();

        for id in ["openai-chat", "openai-resp"] {
            let probe = aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
                .args(["provider", "check", id, "--format", "json"])
                .output()
                .expect("run provider check");
            assert!(
                probe.status.success(),
                "provider check {id} failed: stdout={} stderr={}",
                String::from_utf8_lossy(&probe.stdout),
                String::from_utf8_lossy(&probe.stderr)
            );
        }

        // Bind external.inference and memory.recall to openai-chat.
        let bindings = json!({
            "aiBusinessBindings": {
                "external.inference": {
                    "providerInstanceId": "openai-chat",
                    "modelId": "mock-chat-model"
                },
                "memory.recall": {
                    "providerInstanceId": "openai-chat",
                    "modelId": "mock-chat-model"
                }
            }
        });
        aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["settings", "save", "--json", &bindings.to_string()])
            .assert()
            .success();

        // 1. Pipe stdin into `aiwc ai run` (raw text output).
        let run_chat = aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["ai", "run"])
            .write_stdin("hello chat")
            .output()
            .expect("run ai chat");
        assert!(
            run_chat.status.success(),
            "ai run failed: stderr={}",
            String::from_utf8_lossy(&run_chat.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&run_chat.stdout).trim(),
            "Hello Chat!"
        );

        // 2. JSON output via --input includes slot, text, elapsedMs, and usage.
        let run_json = aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["--format", "json", "ai", "run", "--input", "hello json"])
            .output()
            .expect("run ai json");
        assert!(
            run_json.status.success(),
            "ai run json failed: stderr={}",
            String::from_utf8_lossy(&run_json.stderr)
        );
        let parsed: Value = serde_json::from_slice(&run_json.stdout).expect("json output");
        assert_eq!(parsed["slot"], "external.inference");
        assert_eq!(parsed["text"], "Hello Chat!");
        assert_eq!(parsed["usage"]["input_tokens"], 12);
        assert_eq!(parsed["usage"]["output_tokens"], 5);

        // Zero execution-scratch directories created on stateless direct HTTP path.
        let scratch_dir = app_home_owned.join("cache").join("execution-scratch");
        assert!(
            !scratch_dir.exists()
                || std::fs::read_dir(&scratch_dir)
                    .map(|mut it| it.next().is_none())
                    .unwrap_or(true),
            "stateless inference must not create execution-scratch workspaces"
        );

        // 3. Switch external.inference to OpenAI Responses API instance.
        let resp_bindings = json!({
            "aiBusinessBindings": {
                "external.inference": {
                    "providerInstanceId": "openai-resp",
                    "modelId": "mock-resp-model"
                },
                "memory.recall": {
                    "providerInstanceId": "openai-chat",
                    "modelId": "mock-chat-model"
                }
            }
        });
        aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["settings", "save", "--json", &resp_bindings.to_string()])
            .assert()
            .success();

        let run_resp = aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["ai", "run", "--input", "hello responses"])
            .output()
            .expect("run ai responses");
        assert!(
            run_resp.status.success(),
            "ai run responses failed: stderr={}",
            String::from_utf8_lossy(&run_resp.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&run_resp.stdout).trim(),
            "Hello Responses!"
        );

        // 4. Reject stateful slot `memory.recall` on `aiwc ai run`.
        aiwc_isolated(&home_owned, &app_home_owned, &db_path_owned)
            .args(["ai", "run", "memory.recall", "--input", "nope"])
            .assert()
            .failure();
    })
    .await
    .expect("spawn_blocking e2e");

    // 5. Verify capability gate blocks DirectHttp from memory.recall with exact missing items.
    let admission = admission_for_purpose(
        AgentExecutionPurpose::Recall,
        &DirectHttpDriver::declared_capabilities(CapabilityProbeState::Confirmed),
    );
    assert!(!admission.allowed);
    assert_eq!(
        admission.missing_ids(),
        vec!["agent_session", "native_resume", "mcp_tools"]
    );
}
