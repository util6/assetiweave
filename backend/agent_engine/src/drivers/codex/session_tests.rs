use std::time::Duration;

use agent_contracts::provider::InteractionMode;
use agent_contracts::{
    ApprovalDecision, MessageId, ModelSelection, PackedPrompt, PermissionMode, ProviderEvent,
    ProviderInstanceConfig, ProviderInstanceId, ProviderSessionId, ProviderThreadBinding,
    ProviderThreadId, ThreadId, TurnId, TurnMessageInput, TurnTerminalStatus,
};
use futures::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;
use crate::drivers::codex::protocol::CodexProtocol;

fn instance() -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse("codex-work").expect("instance"),
        agent_contracts::DriverKind::Codex,
    )
}

fn open_input() -> OpenSessionRequest {
    OpenSessionRequest {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        provider_session_id: ProviderSessionId::parse("session-1").expect("session"),
        instance_config: instance(),
        storage_layout: agent_contracts::StorageLayout::AuthOverlay,
        cwd: "/tmp".to_string(),
        extra_roots: Vec::new(),
        permission_mode: PermissionMode::Supervised,
        interaction_mode: InteractionMode::Default,
        model_selection: None,
        resume_native_thread_id: None,
        execution_mode: None,
    }
}

fn ensure_input() -> EnsureThreadRequest {
    EnsureThreadRequest {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        title: None,
        model_selection: ModelSelection {
            instance_id: ProviderInstanceId::parse("codex-work").expect("instance"),
            model: "gpt-6.1-sol".to_string(),
            options: Default::default(),
        },
        permission_mode: PermissionMode::AutoAcceptEdits,
        interaction_mode: InteractionMode::Default,
        existing_binding: None,
        force_new_native_thread: false,
    }
}

fn turn_input(binding: ProviderThreadBinding) -> StartTurnRequest {
    StartTurnRequest {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        turn_id: TurnId::parse("turn-1").expect("turn"),
        binding,
        message: TurnMessageInput {
            message_id: MessageId::parse("message-1").expect("message"),
            packed_prompt: PackedPrompt {
                text: "Hello Codex".to_string(),
                inline_context_len: 0,
                raw_user_input: "Hello Codex".to_string(),
            },
            attachments: Vec::new(),
        },
        model_selection: ModelSelection {
            instance_id: ProviderInstanceId::parse("codex-work").expect("instance"),
            model: "gpt-6.1-sol".to_string(),
            options: Default::default(),
        },
        permission_mode: PermissionMode::Supervised,
        interaction_mode: InteractionMode::Default,
        resume: false,
        continuation: false,
    }
}

async fn write(writer: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>, value: Value) {
    let mut line = serde_json::to_vec(&value).expect("json");
    line.push(b'\n');
    writer.write_all(&line).await.expect("write");
    writer.flush().await.expect("flush");
}

fn protocol_pair() -> (CodexProtocol, tokio::io::DuplexStream) {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(client);
    (CodexProtocol::from_io(reader, writer), server)
}

#[tokio::test]
async fn streams_turn_text_and_terminal_events() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            let Some(method) = frame.get("method").and_then(Value::as_str) else {
                continue;
            };
            let id = frame.get("id").cloned();
            match method {
                "initialize" => {
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "userAgent": "codex/0.155.0" } }),
                    )
                    .await;
                }
                "thread/start" => {
                    assert_eq!(frame["params"]["cwd"], "/tmp");
                    assert_eq!(frame["params"]["model"], "gpt-6.1-sol");
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "thread": { "id": "native-thread-1" } } }),
                    )
                    .await;
                }
                "turn/start" => {
                    assert_eq!(frame["params"]["cwd"], "/tmp");
                    assert_eq!(frame["params"]["model"], "gpt-6.1-sol");
                    assert_eq!(frame["params"]["collaborationMode"]["mode"], "default");
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "turn": { "id": "native-turn-1" } } }),
                    )
                    .await;
                    write(
                        &mut writer,
                        json!({ "method": "turn/started", "params": { "turn": { "id": "native-turn-1" } } }),
                    )
                    .await;
                    write(
                        &mut writer,
                        json!({ "method": "item/agentMessage/delta", "params": { "turnId": "native-turn-1", "itemId": "msg-1", "delta": "Hello" } }),
                    )
                    .await;
                    write(
                        &mut writer,
                        json!({ "method": "item/completed", "params": { "turnId": "native-turn-1", "item": { "id": "msg-1", "type": "agentMessage", "text": "Hello world" } } }),
                    )
                    .await;
                    write(
                        &mut writer,
                        json!({ "method": "turn/completed", "params": { "turn": { "id": "native-turn-1", "status": "completed" } } }),
                    )
                    .await;
                }
                _ => {}
            }
        }
    });

    let session = open_with_protocol(open_input(), protocol, None)
        .await
        .expect("session");
    let binding = session.ensure_thread(ensure_input()).await.expect("thread");
    assert_eq!(binding.native_thread_id.as_deref(), Some("native-thread-1"));
    let mut events = session.subscribe_events();
    session.start_turn(turn_input(binding)).await.expect("turn");

    let mut seen = Vec::new();
    for _ in 0..6 {
        let event = tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .expect("event timeout")
            .expect("stream")
            .expect("event");
        seen.push(event);
        if matches!(seen.last(), Some(ProviderEvent::TurnTerminal { .. })) {
            break;
        }
    }
    assert!(seen.iter().any(|event| matches!(
        event,
        ProviderEvent::TextDelta { delta, .. } if delta == "Hello"
    )));
    assert!(seen.iter().any(|event| matches!(
        event,
        ProviderEvent::TextCompleted { full_text, .. } if full_text == "Hello world"
    )));
    assert!(seen.iter().any(|event| matches!(
        event,
        ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Completed,
            ..
        }
    )));
    server_task.abort();
}

#[tokio::test]
async fn resumes_the_native_thread_from_the_open_request() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            let Some(method) = frame.get("method").and_then(Value::as_str) else {
                continue;
            };
            let id = frame.get("id").cloned();
            match method {
                "initialize" => {
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "userAgent": "codex/0.155.0" } }),
                    )
                    .await;
                }
                "thread/resume" => {
                    assert_eq!(frame["params"]["threadId"], "native-thread-9");
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "thread": { "id": "native-thread-9" } } }),
                    )
                    .await;
                    break;
                }
                _ => {}
            }
        }
    });

    let mut input = open_input();
    input.resume_native_thread_id = Some("native-thread-9".to_string());
    let session = open_with_protocol(input, protocol, None)
        .await
        .expect("session");
    let binding = session.ensure_thread(ensure_input()).await.expect("thread");
    assert_eq!(binding.native_thread_id.as_deref(), Some("native-thread-9"));
    server_task.await.expect("server task");
}

#[tokio::test]
async fn default_model_sentinel_is_omitted_from_thread_start() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            let Some(method) = frame.get("method").and_then(Value::as_str) else {
                continue;
            };
            let id = frame.get("id").cloned();
            match method {
                "initialize" => {
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "userAgent": "codex/0.155.0" } }),
                    )
                    .await;
                }
                "thread/start" => {
                    assert!(frame["params"].get("model").is_none());
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "thread": { "id": "native-thread-1" } } }),
                    )
                    .await;
                    break;
                }
                _ => {}
            }
        }
    });

    let mut input = ensure_input();
    input.model_selection.model = "Default".to_string();
    let session = open_with_protocol(open_input(), protocol, None)
        .await
        .expect("session");
    session.ensure_thread(input).await.expect("thread");
    server_task.await.expect("server task");
}

#[tokio::test]
async fn plan_mode_requires_a_concrete_model() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            if frame.get("method").and_then(Value::as_str) == Some("initialize") {
                write(
                    &mut writer,
                    json!({
                        "id": frame.get("id").cloned(),
                        "result": { "userAgent": "codex/0.155.0" }
                    }),
                )
                .await;
                break;
            }
        }
    });
    let session = open_with_protocol(open_input(), protocol, Some("native-thread-1".to_string()))
        .await
        .expect("session");
    let binding = ProviderThreadBinding {
        provider_thread_id: ProviderThreadId::parse("native-thread-1").expect("thread"),
        driver: agent_contracts::DriverKind::Codex,
        instance_id: ProviderInstanceId::parse("codex-work").expect("instance"),
        native_thread_id: Some("native-thread-1".to_string()),
        native_storage_root: None,
    };
    let mut turn = turn_input(binding);
    turn.interaction_mode = agent_contracts::provider::InteractionMode::Plan;
    turn.model_selection.model = "Default".to_string();
    let error = session
        .start_turn(turn)
        .await
        .expect_err("plan mode needs a model");
    assert!(matches!(error, ProviderError::Validation { .. }));
    server_task.await.expect("server task");
}

#[tokio::test]
async fn answers_command_approval_inside_a_turn() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        let mut answered = None;
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            if frame.get("id") == Some(&json!("approval-1")) {
                answered = Some(frame);
                write(
                    &mut writer,
                    json!({ "method": "turn/completed", "params": { "turn": { "id": "native-turn-1", "status": "completed" } } }),
                )
                .await;
                break;
            }
            let Some(method) = frame.get("method").and_then(Value::as_str) else {
                continue;
            };
            let id = frame.get("id").cloned();
            match method {
                "initialize" => {
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "userAgent": "codex/0.155.0" } }),
                    )
                    .await;
                }
                "thread/start" => {
                    assert_eq!(frame["params"]["cwd"], "/tmp");
                    assert_eq!(frame["params"]["model"], "gpt-6.1-sol");
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "thread": { "id": "native-thread-1" } } }),
                    )
                    .await;
                }
                "turn/start" => {
                    assert_eq!(frame["params"]["cwd"], "/tmp");
                    assert_eq!(frame["params"]["model"], "gpt-6.1-sol");
                    assert_eq!(frame["params"]["collaborationMode"]["mode"], "default");
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "turn": { "id": "native-turn-1" } } }),
                    )
                    .await;
                    write(
                        &mut writer,
                        json!({
                            "id": "approval-1",
                            "method": "item/commandExecution/requestApproval",
                            "params": {
                                "threadId": "native-thread-1",
                                "turnId": "native-turn-1",
                                "itemId": "cmd-1",
                                "command": "ls",
                            },
                        }),
                    )
                    .await;
                }
                _ => {}
            }
        }
        answered
    });

    let session = open_with_protocol(open_input(), protocol, None)
        .await
        .expect("session");
    let binding = session.ensure_thread(ensure_input()).await.expect("thread");
    let mut events = session.subscribe_events();
    session.start_turn(turn_input(binding)).await.expect("turn");

    let request_id = loop {
        let event = tokio::time::timeout(Duration::from_secs(2), events.next())
            .await
            .expect("event timeout")
            .expect("stream")
            .expect("event");
        if let ProviderEvent::ApprovalRequested { request_id, .. } = event {
            break request_id;
        }
    };
    session
        .respond_runtime_request(RuntimeRequestResponse {
            request_id: request_id.clone(),
            decision: Some(ApprovalDecision::Accept),
            option_id: None,
            feedback: None,
            answers: None,
        })
        .await
        .expect("respond");

    let answered = server_task.await.expect("server");
    let answered = answered.expect("approval answered");
    assert_eq!(answered["id"], "approval-1");
    assert_eq!(answered["result"]["decision"], "accept");
    assert_eq!(request_id.as_str(), "codex-request-cmd-1");
}

#[test]
fn thread_start_takes_the_plain_sandbox_mode_string() {
    // `thread/start.sandbox` is a plain enum string; sending the tagged object makes the
    // whole call fail with `unknown variant 'type'` (codex-cli 0.174.0).
    assert_eq!(
        approval_policy(PermissionMode::Supervised),
        ("untrusted", "read-only")
    );
    assert_eq!(
        approval_policy(PermissionMode::AutoAcceptEdits),
        ("on-request", "workspace-write")
    );
    assert_eq!(
        approval_policy(PermissionMode::Auto),
        ("on-request", "workspace-write")
    );
    assert_eq!(
        approval_policy(PermissionMode::FullAccess),
        ("never", "danger-full-access")
    );
}

#[test]
fn turn_start_takes_the_tagged_sandbox_policy_object() {
    assert_eq!(
        sandbox_policy(PermissionMode::Supervised),
        json!({ "type": "readOnly" })
    );
    assert_eq!(
        sandbox_policy(PermissionMode::Auto),
        json!({ "type": "workspaceWrite" })
    );
    assert_eq!(
        sandbox_policy(PermissionMode::FullAccess),
        json!({ "type": "dangerFullAccess" })
    );
}

/// Serves just enough of the app-server protocol to observe one `thread/start`.
async fn observe_thread_start(
    mode: agent_contracts::AgentExecutionMode,
    permission_mode: PermissionMode,
) -> Value {
    let (protocol, server) = protocol_pair();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        let mut lines = BufReader::new(reader).lines();
        let mut tx = Some(tx);
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            let Some(method) = frame.get("method").and_then(Value::as_str) else {
                continue;
            };
            let id = frame.get("id").cloned();
            match method {
                "initialize" => {
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "userAgent": "codex/0.174.0" } }),
                    )
                    .await;
                }
                "thread/start" => {
                    if let Some(tx) = tx.take() {
                        let _ = tx.send(frame["params"].clone());
                    }
                    write(
                        &mut writer,
                        json!({ "id": id, "result": { "thread": { "id": "native-thread-1" } } }),
                    )
                    .await;
                }
                _ => {}
            }
        }
    });

    let mut input = open_input();
    input.execution_mode = Some(mode);
    let session = open_with_protocol(input, protocol, None)
        .await
        .expect("session");
    let mut ensure = ensure_input();
    ensure.permission_mode = permission_mode;
    session.ensure_thread(ensure).await.expect("thread");
    rx.await.expect("thread/start observed")
}

#[tokio::test]
async fn one_shot_thread_start_is_ephemeral_read_only_and_mounts_no_user_mcp_server() {
    let params = observe_thread_start(
        agent_contracts::AgentExecutionMode::OneShot,
        PermissionMode::Supervised,
    )
    .await;
    assert_eq!(params["ephemeral"], json!(true));
    assert_eq!(params["sandbox"], json!("read-only"));
    assert_eq!(params["approvalPolicy"], json!("untrusted"));
    assert_eq!(
        params["config"]["mcp_servers"],
        json!({}),
        "the user's own MCP servers must not be mounted into an internal one-shot task"
    );
}

#[tokio::test]
async fn one_shot_clamps_full_access_to_read_only_sandbox() {
    let params = observe_thread_start(
        agent_contracts::AgentExecutionMode::OneShot,
        PermissionMode::FullAccess,
    )
    .await;
    assert_eq!(params["ephemeral"], json!(true));
    assert_eq!(params["sandbox"], json!("read-only"));
    assert_eq!(params["approvalPolicy"], json!("untrusted"));
    assert_eq!(params["config"]["mcp_servers"], json!({}));
}

#[tokio::test]
async fn persistent_thread_start_keeps_native_state_and_user_mcp_servers() {
    let params = observe_thread_start(
        agent_contracts::AgentExecutionMode::Persistent {
            context_key: "recall".to_string(),
            replay: false,
            restore_only: false,
        },
        PermissionMode::AutoAcceptEdits,
    )
    .await;
    assert!(
        params.get("ephemeral").is_none(),
        "a persistent session must keep its native thread: {params}"
    );
    assert!(
        params["config"].get("mcp_servers").is_none(),
        "a persistent session must not lose the user's MCP servers: {params}"
    );
}
