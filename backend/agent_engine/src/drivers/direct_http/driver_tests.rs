use std::sync::{Arc, Mutex};

use agent_contracts::{
    CapabilityProbeState, DriverKind, ExecutionCancellation, InferenceContentPart, InferenceEvent,
    InferenceInput, InferenceMessage, InferenceRequest, InferenceResponseFormat, InferenceRole,
    InferenceStopReason, InferenceToolCall, InferenceWireApi, OpenSessionRequest, PermissionMode,
    ProbeMode, ProviderAdapter, ProviderAuthStatus, ProviderEnvVar, ProviderError,
    ProviderHealthState, ProviderInstanceConfig, ProviderInstanceId, ProviderSessionId,
    StorageLayout, ThreadId,
};
use futures::StreamExt;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::DirectHttpDriver;

struct MockReply {
    status: u16,
    content_type: &'static str,
    headers: Vec<(&'static str, String)>,
    body: String,
}

#[derive(Clone, Debug)]
struct SeenRequest {
    method: String,
    path: String,
    auth: Option<String>,
    body: String,
}

struct MockServer {
    addr: String,
    seen: Arc<Mutex<Vec<SeenRequest>>>,
    task: tokio::task::JoinHandle<()>,
}

impl MockServer {
    async fn start<F>(handler: F) -> Self
    where
        F: Fn(&SeenRequest) -> MockReply + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = format!("http://{}/v1", listener.local_addr().expect("addr"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_clone = Arc::clone(&seen);
        let handler = Arc::new(handler);
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let handler = Arc::clone(&handler);
                let seen = Arc::clone(&seen_clone);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut header_end = None;
                    let mut content_length = 0usize;
                    loop {
                        let Ok(n) = stream.read(&mut tmp).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let head = String::from_utf8_lossy(&buf[..pos]);
                                for line in head.lines().skip(1) {
                                    if let Some((k, v)) = line.split_once(':') {
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            content_length = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(end) = header_end {
                            if buf.len() >= end + content_length {
                                break;
                            }
                        }
                    }
                    let Some(end) = header_end else { return };
                    let head = String::from_utf8_lossy(&buf[..end - 4]).to_string();
                    let mut lines = head.lines();
                    let req_line = lines.next().unwrap_or_default();
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or_default().to_string();
                    let path = parts.next().unwrap_or_default().to_string();
                    let auth = lines.find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case("authorization")
                            .then(|| v.trim().to_string())
                    });
                    let body = String::from_utf8_lossy(&buf[end..end + content_length]).to_string();
                    let req = SeenRequest {
                        method,
                        path,
                        auth,
                        body,
                    };
                    seen.lock().expect("lock").push(req.clone());
                    let reply = handler(&req);
                    let mut resp = format!(
                        "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        reply.status,
                        reply.content_type,
                        reply.body.len()
                    );
                    for (k, v) in reply.headers {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str("\r\n");
                    resp.push_str(&reply.body);
                    let _ = stream.write_all(resp.as_bytes()).await;
                    let _ = stream.flush().await;
                });
            }
        });
        Self { addr, seen, task }
    }

    fn requests(&self) -> Vec<SeenRequest> {
        self.seen.lock().expect("lock").clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn config(base_url: &str, wire_api: InferenceWireApi, key: Option<&str>) -> ProviderInstanceConfig {
    let mut cfg = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("openai-local").expect("id"),
        DriverKind::DirectHttp,
    );
    cfg.driver_config = Some(json!({
        "baseUrl": base_url,
        "wireApi": wire_api.as_str(),
    }));
    if let Some(key) = key {
        cfg.env_overrides.push(ProviderEnvVar {
            name: "OPENAI_API_KEY".to_string(),
            value: key.to_string(),
            sensitive: true,
            secret_ref: Some("OPENAI_API_KEY".to_string()),
        });
    }
    cfg
}

#[tokio::test]
async fn passive_and_active_probe_models_and_honest_auth_and_rate_limit_errors() {
    let server = MockServer::start(|req| match req.auth.as_deref() {
        Some("Bearer sk-ok") => MockReply {
            status: 200,
            content_type: "application/json",
            headers: Vec::new(),
            body: json!({
                "data": [{ "id": "gpt-4o-mini" }, { "id": "gpt-4.1" }, { "id": "gpt-4o-mini" }]
            })
            .to_string(),
        },
        Some("Bearer sk-429") => MockReply {
            status: 429,
            content_type: "application/json",
            headers: vec![("Retry-After", "45".to_string())],
            body: json!({ "error": { "message": "Rate limit hit" } }).to_string(),
        },
        None => MockReply {
            status: 200,
            content_type: "application/json",
            headers: Vec::new(),
            body: json!({ "data": [{ "id": "llama3.2" }] }).to_string(),
        },
        _ => MockReply {
            status: 401,
            content_type: "application/json",
            headers: Vec::new(),
            body: json!({ "error": { "message": "Invalid API key" } }).to_string(),
        },
    })
    .await;

    let driver = DirectHttpDriver::new();

    // Passive probe stays unprobed warning without calling /models.
    let passive = driver
        .probe_status(
            &config(
                &server.addr,
                InferenceWireApi::OpenAiChatCompletions,
                Some("sk-ok"),
            ),
            ProbeMode::Passive,
        )
        .await
        .expect("passive");
    assert_eq!(passive.state, ProviderHealthState::Warning);
    assert_eq!(
        passive.capabilities.probe_state,
        CapabilityProbeState::Unprobed
    );
    assert!(passive.models.is_empty());
    assert!(server.requests().is_empty());

    // Active probe discovers sorted deduped live models and confirms stateless capabilities only.
    let ok = driver
        .probe_status(
            &config(
                &server.addr,
                InferenceWireApi::OpenAiChatCompletions,
                Some("sk-ok"),
            ),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("active ok");
    assert_eq!(ok.state, ProviderHealthState::Ready);
    assert_eq!(ok.auth_status, ProviderAuthStatus::Authenticated);
    assert_eq!(ok.capabilities.probe_state, CapabilityProbeState::Confirmed);
    assert!(ok.capabilities.supports_stateless_inference);
    assert!(ok.capabilities.supports_ephemeral_session);
    assert!(!ok.capabilities.supports_agent_session);
    assert!(!ok.capabilities.supports_mcp_tools);
    assert_eq!(
        ok.models
            .iter()
            .map(|m| m.slug.as_str())
            .collect::<Vec<_>>(),
        vec!["gpt-4.1", "gpt-4o-mini"]
    );

    // Local server with empty API key succeeds without Authorization header.
    let local = driver
        .probe_status(
            &config(&server.addr, InferenceWireApi::OpenAiChatCompletions, None),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("local ok");
    assert_eq!(local.state, ProviderHealthState::Ready);
    assert_eq!(local.models[0].slug, "llama3.2");

    // 401 -> Unauthenticated + auth_required.
    let unauth = driver
        .probe_status(
            &config(
                &server.addr,
                InferenceWireApi::OpenAiChatCompletions,
                Some("sk-bad"),
            ),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("unauth snapshot");
    assert_eq!(unauth.state, ProviderHealthState::Error);
    assert_eq!(unauth.auth_status, ProviderAuthStatus::Unauthenticated);
    assert_eq!(unauth.error_code.as_deref(), Some("auth_required"));

    // 429 -> usage_limit + Retry-After cooldown.
    let limited = driver
        .probe_status(
            &config(
                &server.addr,
                InferenceWireApi::OpenAiChatCompletions,
                Some("sk-429"),
            ),
            ProbeMode::ActiveRefresh,
        )
        .await
        .expect("429 snapshot");
    assert_eq!(limited.error_code.as_deref(), Some("usage_limit"));
    assert!(limited.cooldown_until.is_some());
    assert_eq!(limited.retryable, Some(true));
}

#[tokio::test]
async fn chat_completions_sse_streams_deltas_and_usage_and_refuses_open_session() {
    let server = MockServer::start(|req| {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/chat/completions");
        let body: serde_json::Value = serde_json::from_str(&req.body).expect("json body");
        assert_eq!(body["response_format"]["type"], "json_object");
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["role"], "user");
        let sse = [
            "data: {\"id\":\"1\",\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{\"content\":\"Hel\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"1\",\"model\":\"gpt-4o-mini\",\"choices\":[{\"delta\":{\"content\":\"lo\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"id\":\"1\",\"model\":\"gpt-4o-mini\",\"choices\":[],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}\n\n",
            "data: [DONE]\n\n",
        ]
        .concat();
        MockReply {
            status: 200,
            content_type: "text/event-stream",
            headers: Vec::new(),
            body: sse,
        }
    })
    .await;

    let driver = DirectHttpDriver::new();
    let cfg = config(
        &server.addr,
        InferenceWireApi::OpenAiChatCompletions,
        Some("sk-ok"),
    );
    let req = InferenceRequest {
        instance_config: cfg.clone(),
        model: "gpt-4o-mini".to_string(),
        input: InferenceInput {
            system_instruction: Some("Reply in JSON".to_string()),
            messages: vec![InferenceMessage::user_text("Hi")],
            tools: Vec::new(),
            response_format: Some(InferenceResponseFormat::JsonObject),
            max_output_tokens: Some(64),
            temperature: Some(0.0),
        },
        timeout_ms: 10_000,
        cancellation: ExecutionCancellation::new(),
    };
    let mut stream = driver.run_inference_stream(req).await.expect("stream");
    let mut deltas = Vec::new();
    let mut completed = None;
    while let Some(item) = stream.next().await {
        match item.expect("event ok") {
            InferenceEvent::TextDelta { text } => deltas.push(text),
            InferenceEvent::Completed(resp) => completed = Some(resp),
            InferenceEvent::ReasoningDelta { .. } => {}
        }
    }
    assert_eq!(deltas, vec!["Hel", "lo"]);
    let resp = completed.expect("completed");
    assert_eq!(resp.text, "Hello");
    assert_eq!(resp.stop_reason, InferenceStopReason::Stop);
    let usage = resp.usage.expect("usage");
    assert_eq!(usage.input_tokens, 10);
    assert_eq!(usage.output_tokens, 2);

    // open_session must honestly return UnsupportedCapability.
    let err = driver
        .open_session(OpenSessionRequest {
            thread_id: ThreadId::parse("t-1").expect("t"),
            provider_session_id: ProviderSessionId::parse("ps-1").expect("ps"),
            instance_config: cfg,
            storage_layout: StorageLayout::AuthOverlay,
            cwd: "/tmp".to_string(),
            extra_roots: Vec::new(),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: agent_contracts::provider::InteractionMode::Default,
            model_selection: None,
            resume_native_thread_id: None,
            execution_mode: None,
        })
        .await;
    assert!(matches!(
        err,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
}

#[tokio::test]
async fn responses_api_sse_supports_multi_turn_tool_history_and_usage() {
    let server = MockServer::start(|req| {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/responses");
        let body: serde_json::Value = serde_json::from_str(&req.body).expect("json body");
        assert_eq!(body["instructions"], "Be helpful.");
        assert_eq!(body["input"][1]["type"], "function_call");
        assert_eq!(body["input"][2]["type"], "function_call_output");
        let sse = [
            "data: {\"type\":\"response.output_text.delta\",\"delta\":\"OK\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"model\":\"gpt-5\",\"output_text\":\"OK\",\"usage\":{\"input_tokens\":7,\"output_tokens\":1}}}\n\n",
        ]
        .concat();
        MockReply {
            status: 200,
            content_type: "text/event-stream",
            headers: Vec::new(),
            body: sse,
        }
    })
    .await;

    let driver = DirectHttpDriver::new();
    let cfg = config(
        &server.addr,
        InferenceWireApi::OpenAiResponses,
        Some("sk-ok"),
    );
    let resp = driver
        .run_inference(InferenceRequest {
            instance_config: cfg,
            model: "gpt-5".to_string(),
            input: InferenceInput {
                system_instruction: Some("Be helpful.".to_string()),
                messages: vec![
                    InferenceMessage::user_text("ping"),
                    InferenceMessage {
                        role: InferenceRole::Assistant,
                        content: vec![InferenceContentPart::ToolCall(InferenceToolCall {
                            id: "call_9".to_string(),
                            name: "noop".to_string(),
                            arguments_json: "{}".to_string(),
                        })],
                    },
                    InferenceMessage {
                        role: InferenceRole::Tool,
                        content: vec![InferenceContentPart::ToolResult {
                            tool_call_id: "call_9".to_string(),
                            content: "done".to_string(),
                            is_error: false,
                        }],
                    },
                ],
                tools: Vec::new(),
                response_format: None,
                max_output_tokens: None,
                temperature: None,
            },
            timeout_ms: 10_000,
            cancellation: ExecutionCancellation::new(),
        })
        .await
        .expect("responses inference");
    assert_eq!(resp.text, "OK");
    let usage = resp.usage.expect("usage");
    assert_eq!(usage.input_tokens, 7);
    assert_eq!(usage.output_tokens, 1);
}

#[test]
fn declared_capabilities_are_conservative_and_none_temperature_is_omitted() {
    let caps = DirectHttpDriver::declared_capabilities(CapabilityProbeState::Confirmed);
    assert!(caps.supports_native_system_instruction);
    assert!(!caps.supports_native_structured_output);

    let req = InferenceRequest {
        instance_config: config(
            "http://127.0.0.1:8080/v1",
            InferenceWireApi::OpenAiChatCompletions,
            None,
        ),
        model: "o3-mini".to_string(),
        input: InferenceInput {
            system_instruction: Some("Be strict".to_string()),
            messages: vec![InferenceMessage::user_text("hello")],
            tools: Vec::new(),
            response_format: Some(InferenceResponseFormat::JsonSchema {
                name: "reply".to_string(),
                schema: json!({ "type": "object" }),
                strict: true,
            }),
            max_output_tokens: Some(128),
            temperature: None,
        },
        timeout_ms: 5_000,
        cancellation: ExecutionCancellation::new(),
    };

    let chat_body = crate::drivers::direct_http::openai_chat::build_chat_body(&req, true);
    assert!(chat_body.get("temperature").is_none());
    assert_eq!(chat_body["messages"][0]["role"], "system");
    assert_eq!(chat_body["response_format"]["type"], "json_schema");

    let responses_body =
        crate::drivers::direct_http::openai_responses::build_responses_body(&req, true);
    assert!(responses_body.get("temperature").is_none());
    assert_eq!(responses_body["instructions"], "Be strict");
    assert_eq!(responses_body["text"]["format"]["type"], "json_schema");
}
