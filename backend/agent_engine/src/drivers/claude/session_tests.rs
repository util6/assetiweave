use std::time::Duration;

use agent_contracts::provider::InteractionMode;
use agent_contracts::{
    ApprovalDecision, EnsureThreadRequest, ForkThreadRequest, MessageId, ModelSelection,
    OpenSessionRequest, PackedPrompt, PermissionMode, ProviderEvent, ProviderInstanceConfig,
    ProviderInstanceId, ProviderSessionId, ProviderThreadBinding, ProviderThreadId, RollbackTarget,
    RollbackThreadRequest, RuntimeRequestId, RuntimeRequestResponse, StartTurnRequest,
    StorageLayout, ThreadId, TurnId, TurnMessageInput, TurnTerminalStatus,
};
use futures::StreamExt;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use super::*;

fn instance() -> ProviderInstanceConfig {
    ProviderInstanceConfig::new(
        ProviderInstanceId::parse("claude-work").expect("instance"),
        agent_contracts::DriverKind::Claude,
    )
}

fn open_input() -> OpenSessionRequest {
    OpenSessionRequest {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        provider_session_id: ProviderSessionId::parse("session-1").expect("session"),
        instance_config: instance(),
        storage_layout: StorageLayout::AuthOverlay,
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
            instance_id: ProviderInstanceId::parse("claude-work").expect("instance"),
            model: "claude-opus-5-5".to_string(),
            options: Default::default(),
        },
        permission_mode: PermissionMode::Supervised,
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
                text: "Hello Claude".to_string(),
                inline_context_len: 0,
                raw_user_input: "Hello Claude".to_string(),
            },
            attachments: Vec::new(),
        },
        model_selection: ModelSelection {
            instance_id: ProviderInstanceId::parse("claude-work").expect("instance"),
            model: "claude-opus-5-5".to_string(),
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

fn protocol_pair() -> (ClaudeProtocol, tokio::io::DuplexStream) {
    let (client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(client);
    (ClaudeProtocol::from_io(reader, writer), server)
}

async fn next_event(events: &mut agent_contracts::ProviderEventStream) -> ProviderEvent {
    tokio::time::timeout(Duration::from_secs(2), events.next())
        .await
        .expect("event timeout")
        .expect("stream")
        .expect("event")
}

#[tokio::test]
async fn streams_turn_text_and_terminal_events() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        write(
            &mut writer,
            json!({ "type": "system", "subtype": "init", "session_id": "session-1" }),
        )
        .await;
        let mut lines = BufReader::new(reader).lines();
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            if frame.get("type").and_then(Value::as_str) != Some("user") {
                continue;
            }
            assert_eq!(
                frame["message"]["content"][0]["text"],
                Value::String("Hello Claude".to_string())
            );
            write(
                &mut writer,
                json!({
                    "type": "stream_event",
                    "event": { "type": "message_start", "message": { "id": "msg-1" } }
                }),
            )
            .await;
            write(
                &mut writer,
                json!({
                    "type": "stream_event",
                    "event": {
                        "type": "content_block_delta",
                        "delta": { "type": "text_delta", "text": "Hel" }
                    }
                }),
            )
            .await;
            write(
                &mut writer,
                json!({
                    "type": "assistant",
                    "message": {
                        "id": "msg-1",
                        "content": [{ "type": "text", "text": "Hello world" }]
                    }
                }),
            )
            .await;
            write(
                &mut writer,
                json!({
                    "type": "result",
                    "subtype": "success",
                    "is_error": false,
                    "num_turns": 1,
                    "usage": { "input_tokens": 3, "output_tokens": 4 }
                }),
            )
            .await;
            break;
        }
    });

    let session = open_with_protocol(open_input(), protocol, None)
        .await
        .expect("session");
    let binding = session.ensure_thread(ensure_input()).await.expect("thread");
    assert_eq!(binding.native_thread_id.as_deref(), Some("session-1"));
    let mut events = session.subscribe_events();
    session.start_turn(turn_input(binding)).await.expect("turn");

    let mut seen = Vec::new();
    for _ in 0..8 {
        let event = next_event(&mut events).await;
        let terminal = matches!(event, ProviderEvent::TurnTerminal { .. });
        seen.push(event);
        if terminal {
            break;
        }
    }
    assert!(seen.iter().any(|event| matches!(
        event,
        ProviderEvent::TextDelta { delta, .. } if delta == "Hel"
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
async fn answers_tool_approval_control_requests() {
    let (protocol, server) = protocol_pair();
    let server_task = tokio::spawn(async move {
        let (reader, mut writer) = tokio::io::split(server);
        write(
            &mut writer,
            json!({ "type": "system", "subtype": "init", "session_id": "session-1" }),
        )
        .await;
        let mut lines = BufReader::new(reader).lines();
        let mut asked = false;
        while let Some(line) = lines.next_line().await.expect("line") {
            let frame: Value = serde_json::from_str(&line).expect("json");
            match frame.get("type").and_then(Value::as_str) {
                Some("user") if !asked => {
                    asked = true;
                    write(
                        &mut writer,
                        json!({
                            "type": "control_request",
                            "request_id": "req-1",
                            "request": {
                                "subtype": "can_use_tool",
                                "tool_name": "Bash",
                                "input": { "command": "ls" }
                            }
                        }),
                    )
                    .await;
                }
                Some("control_response") => {
                    let response = &frame["response"];
                    assert_eq!(response["request_id"], "req-1");
                    assert_eq!(response["response"]["behavior"], "allow");
                    write(
                        &mut writer,
                        json!({
                            "type": "result",
                            "subtype": "success",
                            "is_error": false,
                            "num_turns": 1
                        }),
                    )
                    .await;
                    break;
                }
                _ => {}
            }
        }
    });

    let session = open_with_protocol(open_input(), protocol, None)
        .await
        .expect("session");
    let binding = session.ensure_thread(ensure_input()).await.expect("thread");
    let mut events = session.subscribe_events();
    session.start_turn(turn_input(binding)).await.expect("turn");

    let request_id = loop {
        match next_event(&mut events).await {
            ProviderEvent::ApprovalRequested { request_id, .. } => break request_id,
            ProviderEvent::TurnTerminal { .. } => panic!("turn ended before approval"),
            _ => {}
        }
    };
    assert_eq!(request_id.as_str(), "claude-request-req-1");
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

    let mut resolved = false;
    let mut completed = false;
    for _ in 0..6 {
        match next_event(&mut events).await {
            ProviderEvent::ApprovalResolved { request_id: id, .. } => {
                assert_eq!(id, request_id);
                resolved = true;
            }
            ProviderEvent::TurnTerminal { status, .. } => {
                completed = status == TurnTerminalStatus::Completed;
                break;
            }
            _ => {}
        }
    }
    assert!(resolved);
    assert!(completed);
    server_task.await.expect("server task");
}

#[tokio::test]
async fn unsupported_native_features_are_refused() {
    let (protocol, server) = protocol_pair();
    drop(server);
    let session = open_with_protocol(open_input(), protocol, Some("session-1".to_string()))
        .await
        .expect("session");
    let binding = session.ensure_thread(ensure_input()).await.expect("thread");
    let provider_thread_id = ProviderThreadId::parse("session-1").expect("thread");

    let rollback = session
        .rollback_thread(RollbackThreadRequest {
            binding: binding.clone(),
            target: RollbackTarget::ThreadStart,
        })
        .await
        .expect_err("rollback must be refused");
    assert!(matches!(
        rollback,
        ProviderError::UnsupportedCapability { ref capability, .. } if capability == "conversation_rollback"
    ));

    let fork = session
        .fork_thread(ForkThreadRequest {
            source_binding: binding,
            provider_turn_id: None,
            target_thread_id: ThreadId::parse("thread-2").expect("thread"),
            model_selection: None,
        })
        .await
        .expect_err("fork must be refused");
    assert!(matches!(
        fork,
        ProviderError::UnsupportedCapability { ref capability, .. } if capability == "native_fork"
    ));

    let snapshot = session
        .read_thread_snapshot(&provider_thread_id)
        .await
        .expect_err("snapshot must be refused");
    assert!(matches!(
        snapshot,
        ProviderError::UnsupportedCapability { ref capability, .. } if capability == "thread_snapshot"
    ));

    let forced = session
        .ensure_thread(EnsureThreadRequest {
            force_new_native_thread: true,
            ..ensure_input()
        })
        .await
        .expect_err("new native thread must be refused");
    assert!(matches!(
        forced,
        ProviderError::UnsupportedCapability { ref capability, .. } if capability == "new_native_thread_per_process"
    ));
}

#[tokio::test]
async fn unknown_runtime_request_is_rejected() {
    let (protocol, server) = protocol_pair();
    drop(server);
    let session = open_with_protocol(open_input(), protocol, Some("session-1".to_string()))
        .await
        .expect("session");
    let error = session
        .respond_runtime_request(RuntimeRequestResponse {
            request_id: RuntimeRequestId::parse("claude-request-missing").expect("request"),
            decision: Some(ApprovalDecision::Accept),
            option_id: None,
            feedback: None,
            answers: None,
        })
        .await
        .expect_err("unknown request");
    assert!(matches!(error, ProviderError::Validation { .. }));
}

/// An old Claude Code that does not know `--no-session-persistence` exits immediately. The
/// traceless request must fail with a diagnostic that names the flag instead of an opaque
/// "did not report a session id" timeout.
#[cfg(unix)]
#[tokio::test]
async fn an_old_cli_without_the_traceless_flag_reports_a_clear_diagnostic() {
    let mut input = open_input();
    input.execution_mode = Some(agent_contracts::AgentExecutionMode::OneShot);
    let protocol = ClaudeProtocol::spawn(
        "/bin/sh",
        &[
            "-c".to_string(),
            "echo 'error: unknown option --no-session-persistence' >&2; exit 2".to_string(),
        ],
        &std::collections::HashMap::new(),
        "/tmp",
    )
    .expect("spawn");
    let session = open_with_protocol(input, protocol, None)
        .await
        .expect("session");

    let error = session
        .ensure_thread(ensure_input())
        .await
        .expect_err("an unsupported flag must fail the session");
    assert!(
        matches!(
            error,
            ProviderError::UnsupportedCapability { ref capability, .. }
                if capability == "no_session_persistence"
        ),
        "unexpected error: {error:?}"
    );
}

/// A CLI that dies for an unrelated reason must keep the generic protocol diagnostic; only the
/// missing flag may be promoted to an unsupported-capability error.
#[cfg(unix)]
#[tokio::test]
async fn an_unrelated_startup_failure_keeps_the_generic_protocol_error() {
    let protocol = ClaudeProtocol::spawn(
        "/bin/sh",
        &[
            "-c".to_string(),
            "echo 'error: credentials expired' >&2; exit 2".to_string(),
        ],
        &std::collections::HashMap::new(),
        "/tmp",
    )
    .expect("spawn");
    let session = open_with_protocol(open_input(), protocol, None)
        .await
        .expect("session");

    let error = session
        .ensure_thread(ensure_input())
        .await
        .expect_err("a dead CLI must fail the session");
    assert!(
        matches!(error, ProviderError::Protocol { .. }),
        "unexpected error: {error:?}"
    );
    assert!(
        error.to_string().contains("credentials expired"),
        "the child's own diagnostic must survive: {error}"
    );
}
