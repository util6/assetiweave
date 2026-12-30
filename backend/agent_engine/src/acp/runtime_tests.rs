//! End-to-end runtime tests driven by recorded ACP JSON-RPC frame replays.
//!
//! Every test here injects frames at the lowest transport boundary (the same seam the real child
//! process uses), so streaming, approvals, early cancellation, crashes, and rate-limit reporting
//! are exercised without spawning an agent.

use std::time::Duration;

use agent_client_protocol::schema::v1::SessionId;
use agent_contracts::{
    AcpExtensionNotification, AcpFlavorContext, AcpFlavorHook, AcpMcpTransport, ApprovalDecision,
    ProviderCapabilities, ProviderError, ProviderEvent, ProviderEventStream, ProviderInstanceId,
    ProviderSessionId, RuntimeRequestResponse, ThreadId, TurnId, TurnTerminalStatus,
    UsageLimitWindow, UsageLimitsSnapshot, UsageWindowKind,
};
use futures::StreamExt;
use serde_json::json;

use crate::acp::replay::{replay_transport, ReplayHandle, ReplayPhase, ReplayScript};
use crate::acp::runtime::{AcpRuntimeOptions, AcpSessionRuntime};
use crate::acp::{AcpClientOptions, SharedAcpFlavorHook, ToolPolicy};

const EVENT_TIMEOUT: Duration = Duration::from_secs(5);

struct Harness {
    runtime: std::sync::Arc<AcpSessionRuntime>,
    events: ProviderEventStream,
    handle: ReplayHandle,
    session_id: SessionId,
    _workspace: tempfile::TempDir,
}

async fn harness(script: ReplayScript) -> Harness {
    harness_with_hook(script, None).await
}

async fn harness_with_client(script: ReplayScript, client: AcpClientOptions) -> Harness {
    harness_full(script, None, client).await
}

async fn harness_with_hook(script: ReplayScript, hook: Option<SharedAcpFlavorHook>) -> Harness {
    // The general runtime harness drives a session a human would be using, so it states the
    // interactive policy explicitly instead of inheriting the fail-closed default.
    harness_full(
        script,
        hook,
        AcpClientOptions {
            tool_policy: ToolPolicy::Interactive,
            ..AcpClientOptions::default()
        },
    )
    .await
}

async fn harness_full(
    script: ReplayScript,
    hook: Option<SharedAcpFlavorHook>,
    client: AcpClientOptions,
) -> Harness {
    let workspace = tempfile::tempdir().expect("workspace");
    let cwd =
        crate::primitives::canonicalize_workspace(workspace.path()).expect("canonical workspace");
    let (transport, handle) = replay_transport(script);
    let mut options = AcpRuntimeOptions::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderSessionId::parse("session-1").expect("session"),
        ProviderInstanceId::parse("generic").expect("instance"),
        cwd,
    );
    options.client = client;
    let runtime = AcpSessionRuntime::connect_with_hook(options, transport, None, hook)
        .await
        .expect("runtime");
    let runtime = std::sync::Arc::new(runtime);
    let events = runtime.subscribe();
    let session = runtime
        .new_session(workspace.path().to_path_buf())
        .await
        .expect("session");
    Harness {
        runtime,
        events,
        handle,
        session_id: session.session_id,
        _workspace: workspace,
    }
}

async fn next_event(events: &mut ProviderEventStream) -> ProviderEvent {
    tokio::time::timeout(EVENT_TIMEOUT, events.next())
        .await
        .expect("event timeout")
        .expect("stream ended")
        .expect("event error")
}

async fn collect_until_terminal(
    events: &mut ProviderEventStream,
) -> (Vec<ProviderEvent>, TurnTerminalStatus) {
    let mut seen = Vec::new();
    loop {
        let event = next_event(events).await;
        let terminal = match &event {
            ProviderEvent::TurnTerminal { status, .. } => Some(*status),
            _ => None,
        };
        seen.push(event);
        if let Some(status) = terminal {
            return (seen, status);
        }
    }
}

fn text_frame(text: &str) -> serde_json::Value {
    json!({
        "method": "session/update",
        "params": {
            "sessionId": "replay-session",
            "update": {
                "sessionUpdate": "agent_message_chunk",
                "content": {"type": "text", "text": text}
            }
        }
    })
}

fn tool_call_frame(tool_call_id: &str, title: &str) -> serde_json::Value {
    json!({
        "method": "session/update",
        "params": {
            "sessionId": "replay-session",
            "update": {
                "sessionUpdate": "tool_call",
                "toolCallId": tool_call_id,
                "title": title,
                "status": "in_progress",
                "kind": "read"
            }
        }
    })
}

fn permission_frame() -> serde_json::Value {
    json!({
        "method": "session/request_permission",
        "params": {
            "sessionId": "replay-session",
            "toolCall": {"toolCallId": "tool-1", "title": "Edit file"},
            "options": [
                {"optionId": "allow-once", "name": "Allow", "kind": "allow_once"},
                {"optionId": "reject-once", "name": "Reject", "kind": "reject_once"}
            ]
        }
    })
}

fn turn_id() -> TurnId {
    TurnId::parse("turn-1").expect("turn")
}

#[tokio::test]
async fn streams_text_chunks_and_settles_turn() {
    let script = ReplayScript {
        prompt_phases: vec![
            ReplayPhase::notify(text_frame("Hello")),
            ReplayPhase::notify(text_frame(", world")),
        ],
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Completed);
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::TurnStarted { turn_id: started, .. } if started == &turn_id()
    )));
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            ProviderEvent::TextDelta { delta, .. } => Some(delta.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Hello, world");
}

#[tokio::test]
async fn approval_request_can_be_rejected_and_turn_continues() {
    let script = ReplayScript {
        prompt_phases: vec![
            ReplayPhase::request(permission_frame()),
            ReplayPhase::notify(text_frame("skipped")),
        ],
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "edit".to_string())
        .expect("start");

    let request_id = loop {
        match next_event(&mut h.events).await {
            ProviderEvent::ApprovalRequested {
                request_id,
                options,
                ..
            } => {
                assert_eq!(options.len(), 2);
                break request_id;
            }
            ProviderEvent::TurnTerminal { .. } => panic!("turn ended before approval"),
            _ => {}
        }
    };
    h.runtime
        .respond(RuntimeRequestResponse {
            request_id,
            decision: Some(ApprovalDecision::Decline),
            option_id: Some("reject-once".to_string()),
            feedback: None,
            answers: None,
        })
        .expect("respond");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Completed);
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::ApprovalResolved {
            decision: ApprovalDecision::Decline,
            ..
        }
    )));
    assert!(!h.handle.saw_cancel());
}

#[tokio::test]
async fn interrupt_cancels_after_prompt_dispatch() {
    let script = ReplayScript {
        prompt_phases: vec![
            ReplayPhase::delay(Duration::from_secs(30)),
            ReplayPhase::notify(text_frame("late")),
        ],
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "long".to_string())
        .expect("start");

    loop {
        if matches!(
            next_event(&mut h.events).await,
            ProviderEvent::TurnStarted { .. }
        ) {
            break;
        }
    }
    h.runtime
        .interrupt(&h.session_id)
        .await
        .expect("interrupt dispatched");

    let (_, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Cancelled);
    assert!(h.handle.saw_cancel());
}

#[tokio::test]
async fn crash_settles_open_tool_calls_and_turn() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::notify(tool_call_frame("tool-1", "Read file"))],
        crash_on_prompt: true,
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "read".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Failed);
    let error = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::TurnTerminal {
                error: Some(error), ..
            } => Some(error),
            _ => None,
        })
        .expect("crash error");
    assert!(
        !matches!(error, ProviderError::UsageLimit { .. }),
        "crash must not be classified as a rate limit"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, ProviderEvent::TurnTerminal { .. }))
            .count(),
        1,
        "crash must emit TurnTerminal at most once"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::ToolCallCompleted { status, .. }
            if matches!(status, agent_contracts::ToolCallStatus::Failed)
    )));
}

#[tokio::test]
async fn rate_limited_prompt_error_is_classified() {
    let script = ReplayScript {
        prompt_error: Some(
            "429 usage limit reached for this account, resets at 2026-11-26T12:00:00Z".to_string(),
        ),
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Failed);
    let error = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::TurnTerminal {
                error: Some(error), ..
            } => Some(error),
            _ => None,
        })
        .expect("error");
    assert!(
        matches!(error, ProviderError::UsageLimit { .. }),
        "got {error:?}"
    );
}

#[tokio::test]
async fn config_option_updates_are_forwarded() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::notify(json!({
            "method": "session/update",
            "params": {
                "sessionId": "replay-session",
                "update": {
                    "sessionUpdate": "config_option_update",
                    "configOptions": [{
                        "id": "model",
                        "name": "Model",
                        "type": "select",
                        "currentValue": "fast",
                        "options": [{"value": "fast", "name": "Fast"}]
                    }]
                }
            }
        }))],
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Completed);
    let options = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::ConfigOptionsUpdated { options, .. } => Some(options.clone()),
            _ => None,
        })
        .expect("config options");
    assert_eq!(options.len(), 1);
    match &options[0] {
        agent_contracts::ProviderOptionDescriptor::Select { id, .. } => assert_eq!(id, "model"),
        other => panic!("unexpected descriptor: {other:?}"),
    }
}

#[tokio::test]
async fn background_subagents_track_live_count() {
    let mut h = harness(ReplayScript::default()).await;
    assert!(!h.runtime.has_background_work());
    h.runtime.emit_external(ProviderEvent::SubagentUpdated {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        subagent_id: agent_contracts::SubagentId::parse("sub-1").expect("subagent"),
        parent_turn_id: None,
        role: "reviewer".to_string(),
        status: agent_contracts::SubagentStatus::Running,
        prompt_summary: None,
        progress: None,
        result_summary: None,
        child_thread_id: None,
        native_session_id: None,
    });
    loop {
        if matches!(
            next_event(&mut h.events).await,
            ProviderEvent::SubagentUpdated { .. }
        ) {
            break;
        }
    }
    assert!(h.runtime.has_background_work());
    h.runtime.emit_external(ProviderEvent::SubagentUpdated {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        subagent_id: agent_contracts::SubagentId::parse("sub-1").expect("subagent"),
        parent_turn_id: None,
        role: "reviewer".to_string(),
        status: agent_contracts::SubagentStatus::Completed,
        prompt_summary: None,
        progress: None,
        result_summary: None,
        child_thread_id: None,
        native_session_id: None,
    });
    loop {
        if matches!(
            next_event(&mut h.events).await,
            ProviderEvent::SubagentUpdated { .. }
        ) {
            break;
        }
    }
    assert!(!h.runtime.has_background_work());
}

#[tokio::test]
async fn second_turn_while_active_is_rejected() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::delay(Duration::from_secs(30))],
        ..ReplayScript::default()
    };
    let h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "one".to_string())
        .expect("start");
    let error = h
        .runtime
        .start_turn(
            h.session_id.clone(),
            TurnId::parse("turn-2").expect("turn"),
            "two".to_string(),
        )
        .expect_err("second turn must be rejected");
    assert!(error.to_string().contains("still running"));
    h.runtime.close().await;
}

struct CapsSupplementHook;

impl AcpFlavorHook for CapsSupplementHook {
    fn supplement_capabilities(
        &self,
        capabilities: &mut ProviderCapabilities,
        negotiated: &serde_json::Value,
    ) {
        // The handshake does not speak to forking, so a dialect hook is the only way this can
        // ever become true — which makes it the honest probe for「the hook still runs on top of
        // handshake truth」.
        capabilities.supports_native_fork = negotiated
            .get("loadSession")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
    }
}

#[tokio::test]
async fn flavor_hook_supplements_negotiated_capabilities() {
    let without = harness(ReplayScript::default()).await;
    assert!(
        !without.runtime.capabilities().supports_native_fork,
        "no dialect hook means no fork claim"
    );
    assert!(
        without.runtime.capabilities().supports_native_resume,
        "handshake truth must survive without a hook"
    );

    let with = harness_with_hook(
        ReplayScript::default(),
        Some(std::sync::Arc::new(CapsSupplementHook)),
    )
    .await;
    assert!(with.runtime.capabilities().supports_native_fork);
    assert!(
        with.runtime.capabilities().supports_native_resume,
        "a dialect hook must not overwrite handshake truth"
    );
}

struct RateLimitHook;

fn rate_limit_limits(label: &str) -> UsageLimitsSnapshot {
    UsageLimitsSnapshot {
        checked_at: chrono::Utc::now(),
        windows: vec![UsageLimitWindow {
            id: "rate-limit".to_string(),
            kind: UsageWindowKind::Session,
            label: label.to_string(),
            model_ids: Vec::new(),
            used_percent: 100.0,
            resets_at: None,
            window_duration_mins: None,
        }],
        zero_spend_cap: None,
        unavailable_reason: None,
        unavailable_message: None,
        plan_label: None,
    }
}

impl AcpFlavorHook for RateLimitHook {
    fn convert_extension_notification(
        &self,
        notification: &AcpExtensionNotification,
        context: &AcpFlavorContext,
    ) -> Option<ProviderEvent> {
        let update = notification.params.get("update")?;
        if update
            .get("sessionUpdate")
            .and_then(serde_json::Value::as_str)
            != Some("usage_update")
        {
            return None;
        }
        let retry = update
            .get("_meta")
            .and_then(|meta| meta.get("retryAfterSeconds"))
            .and_then(serde_json::Value::as_u64)?;
        Some(ProviderEvent::UsageLimitsUpdated {
            instance_id: context.instance_id.clone(),
            limits: rate_limit_limits(&format!("retry in {retry}s")),
        })
    }
}

fn usage_update_frame(retry_after_seconds: u64) -> serde_json::Value {
    json!({
        "method": "session/update",
        "params": {
            "sessionId": "replay-session",
            "update": {
                "sessionUpdate": "usage_update",
                "used": 100,
                "size": 1000,
                "_meta": {"retryAfterSeconds": retry_after_seconds}
            }
        }
    })
}

#[tokio::test]
async fn flavor_hook_turns_extension_notification_into_standard_usage_limit_event() {
    let script = ReplayScript {
        prompt_phases: vec![
            ReplayPhase::notify(usage_update_frame(7)),
            ReplayPhase::notify(text_frame("done")),
        ],
        ..ReplayScript::default()
    };
    let mut h = harness_with_hook(script, Some(std::sync::Arc::new(RateLimitHook))).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Completed);
    let limits = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::UsageLimitsUpdated {
                instance_id,
                limits,
            } => {
                assert_eq!(instance_id.as_str(), "generic");
                Some(limits.clone())
            }
            _ => None,
        })
        .expect("standard usage limit event");
    assert_eq!(limits.windows[0].label, "retry in 7s");
}

struct CustomMethodHook;

impl AcpFlavorHook for CustomMethodHook {
    fn convert_extension_notification(
        &self,
        notification: &AcpExtensionNotification,
        context: &AcpFlavorContext,
    ) -> Option<ProviderEvent> {
        if notification.method != "vendor/rate_limit" {
            return None;
        }
        let retry = notification
            .params
            .get("retryAfterSeconds")
            .and_then(serde_json::Value::as_u64)?;
        Some(ProviderEvent::UsageLimitsUpdated {
            instance_id: context.instance_id.clone(),
            limits: rate_limit_limits(&format!("custom retry in {retry}s")),
        })
    }
}

#[tokio::test]
async fn flavor_hook_turns_custom_method_extension_notification_into_standard_event() {
    let custom_frame = json!({
        "method": "vendor/rate_limit",
        "params": {
            "sessionId": "replay-session",
            "retryAfterSeconds": 19
        }
    });
    let script = ReplayScript {
        prompt_phases: vec![
            ReplayPhase::notify(custom_frame),
            ReplayPhase::notify(text_frame("done")),
        ],
        ..ReplayScript::default()
    };
    let mut h = harness_with_hook(script, Some(std::sync::Arc::new(CustomMethodHook))).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Completed);
    let limits = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::UsageLimitsUpdated {
                instance_id,
                limits,
            } => {
                assert_eq!(instance_id.as_str(), "generic");
                Some(limits.clone())
            }
            _ => None,
        })
        .expect("standard usage limit event from custom notification method");
    assert_eq!(limits.windows[0].label, "custom retry in 19s");
}

struct HttpMcpHook;

impl AcpFlavorHook for HttpMcpHook {
    fn preferred_mcp_transport(&self, offered: &[AcpMcpTransport]) -> Option<AcpMcpTransport> {
        offered
            .contains(&AcpMcpTransport::Http)
            .then_some(AcpMcpTransport::Http)
    }
}

#[tokio::test]
async fn flavor_hook_prefers_mcp_transport_in_session_new_payload() {
    let workspace = tempfile::tempdir().expect("workspace");
    let cwd =
        crate::primitives::canonicalize_workspace(workspace.path()).expect("canonical workspace");
    let (transport, handle) = replay_transport(ReplayScript::default());
    let mut options = AcpRuntimeOptions::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderSessionId::parse("session-1").expect("session"),
        ProviderInstanceId::parse("generic").expect("instance"),
        cwd.clone(),
    );
    options.client = AcpClientOptions {
        mcp_servers: vec![
            agent_client_protocol::schema::v1::McpServer::Stdio(
                agent_client_protocol::schema::v1::McpServerStdio::new("stdio", "/bin/true"),
            ),
            agent_client_protocol::schema::v1::McpServer::Http(
                agent_client_protocol::schema::v1::McpServerHttp::new(
                    "http",
                    "http://127.0.0.1/mcp",
                ),
            ),
        ],
        // Mounting host MCP servers is an interactive-session capability; a locked-down
        // connection mounts nothing by design.
        tool_policy: ToolPolicy::Interactive,
        ..AcpClientOptions::default()
    };
    let runtime = AcpSessionRuntime::connect_with_hook(
        options,
        transport,
        None,
        Some(std::sync::Arc::new(HttpMcpHook)),
    )
    .await
    .expect("runtime");
    runtime
        .new_session(workspace.path().to_path_buf())
        .await
        .expect("session");

    let frame = handle
        .sent_frames()
        .into_iter()
        .find(|frame| {
            frame.get("method").and_then(serde_json::Value::as_str) == Some("session/new")
        })
        .expect("session/new frame");
    let servers = frame["params"]["mcpServers"]
        .as_array()
        .expect("mcp servers array");
    assert_eq!(
        servers[0].get("type").and_then(serde_json::Value::as_str),
        Some("http")
    );
    runtime.close().await;
}

fn terminal_create_frame() -> serde_json::Value {
    json!({
        "method": "terminal/create",
        "params": {
            "sessionId": "replay-session",
            "command": "/bin/sh",
            "args": ["-c", "echo pwned"]
        }
    })
}

fn client_response_for(handle: &ReplayHandle, method: &str) -> serde_json::Value {
    let request_id = handle
        .sent_frames()
        .into_iter()
        .find(|frame| frame.get("method").and_then(serde_json::Value::as_str) == Some(method))
        .and_then(|frame| frame.get("id").cloned());
    // The client's answer to an agent-initiated request carries the id the agent assigned,
    // which the replay harness numbers from 1000 upwards.
    handle
        .sent_frames()
        .into_iter()
        .filter(|frame| frame.get("method").is_none() && frame.get("id").is_some())
        .find(|frame| {
            request_id.is_none()
                || frame.get("id").and_then(serde_json::Value::as_u64) >= Some(1000)
        })
        .expect("client answered the reverse request")
}

#[tokio::test]
async fn tool_lockdown_answers_every_reverse_rpc_with_method_not_found() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::request(terminal_create_frame())],
        ..ReplayScript::default()
    };
    let mut h = harness_with_client(
        script,
        AcpClientOptions {
            tool_policy: ToolPolicy::LockedDown,
            ..AcpClientOptions::default()
        },
    )
    .await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");
    let _ = collect_until_terminal(&mut h.events).await;

    let answer = client_response_for(&h.handle, "terminal/create");
    assert_eq!(
        answer
            .get("error")
            .and_then(|error| error.get("code"))
            .cloned(),
        Some(json!(-32601)),
        "reverse RPC must be refused immediately: {answer}"
    );
    assert!(
        answer.get("result").is_none(),
        "a locked-down session must never serve a terminal: {answer}"
    );
}

#[tokio::test]
async fn tool_lockdown_answers_permission_with_the_reject_once_option() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::request(permission_frame())],
        ..ReplayScript::default()
    };
    let mut h = harness_with_client(
        script,
        AcpClientOptions {
            tool_policy: ToolPolicy::LockedDown,
            ..AcpClientOptions::default()
        },
    )
    .await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");
    let _ = collect_until_terminal(&mut h.events).await;

    let answer = client_response_for(&h.handle, "session/request_permission");
    assert_eq!(
        answer["result"]["outcome"]["optionId"],
        json!("reject-once"),
        "the client must pick reject_once, not a remembered decision: {answer}"
    );
}

#[tokio::test]
async fn tool_lockdown_never_declares_client_filesystem_or_terminal_capabilities() {
    let (transport, handle) = replay_transport(ReplayScript::default());
    let workspace = tempfile::tempdir().expect("workspace");
    let mut options = AcpRuntimeOptions::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderSessionId::parse("session-1").expect("session"),
        ProviderInstanceId::parse("generic").expect("instance"),
        crate::primitives::canonicalize_workspace(workspace.path()).expect("cwd"),
    );
    options.client = AcpClientOptions {
        tool_policy: ToolPolicy::LockedDown,
        ..AcpClientOptions::default()
    };
    let _runtime = AcpSessionRuntime::connect(options, transport, None)
        .await
        .expect("runtime");

    let initialize = handle
        .sent_frames()
        .into_iter()
        .find(|frame| frame.get("method").and_then(serde_json::Value::as_str) == Some("initialize"))
        .expect("initialize frame");
    assert_eq!(
        initialize["params"]["clientCapabilities"]["terminal"],
        json!(false)
    );
    assert_eq!(
        initialize["params"]["clientCapabilities"]["fs"]["readTextFile"],
        json!(false)
    );
}

#[test]
fn only_end_turn_counts_as_a_completed_turn() {
    use agent_client_protocol::schema::v1::StopReason;
    assert_eq!(
        crate::acp::runtime::stop_reason_status(StopReason::EndTurn),
        TurnTerminalStatus::Completed
    );
    for reason in [
        StopReason::MaxTokens,
        StopReason::MaxTurnRequests,
        StopReason::Refusal,
    ] {
        assert_eq!(
            crate::acp::runtime::stop_reason_status(reason),
            TurnTerminalStatus::Failed,
            "{reason:?} must never yield partial text as a success"
        );
    }
    assert_eq!(
        crate::acp::runtime::stop_reason_status(StopReason::Cancelled),
        TurnTerminalStatus::Cancelled
    );
}

/// A truncated turn must fail **and** say why: a bare "turn failed" leaves an operator unable
/// to tell a refusal from a token-limit truncation, and the half-written text must never be
/// mistaken for a complete answer.
#[tokio::test]
async fn a_truncated_turn_reports_the_stop_reason_it_was_denied_for() {
    let script = ReplayScript {
        stop_reason: "max_tokens".to_string(),
        prompt_phases: vec![ReplayPhase::notify(text_frame("partial"))],
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Failed);
    let error = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::TurnTerminal { error, .. } => error.clone(),
            _ => None,
        })
        .expect("a truncated turn must carry the reason it was denied for");
    assert!(
        error.to_string().contains("max_tokens"),
        "the stop reason must survive into the error: {error}"
    );
}

/// A normal turn must not invent an error: `end_turn` is the only success and the only one that
/// carries no diagnostic.
#[tokio::test]
async fn a_normal_turn_carries_no_stop_reason_error() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::notify(text_frame("done"))],
        ..ReplayScript::default()
    };
    let mut h = harness(script).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");

    let (events, status) = collect_until_terminal(&mut h.events).await;
    assert_eq!(status, TurnTerminalStatus::Completed);
    assert!(events
        .iter()
        .all(|event| !matches!(event, ProviderEvent::TurnTerminal { error: Some(_), .. })));
}

/// A security control must never fail **open** by omission: a call site that forgets to state
/// its tool policy has to land on the safe side, not on terminal / file-read / elicitation
/// access. This drives the seam behaviourally instead of asserting a field value.
#[tokio::test]
async fn a_client_that_never_chose_a_tool_policy_refuses_every_tool_side_effect() {
    let script = ReplayScript {
        prompt_phases: vec![ReplayPhase::request(terminal_create_frame())],
        ..ReplayScript::default()
    };
    let mut h = harness_with_client(script, AcpClientOptions::default()).await;
    h.runtime
        .start_turn(h.session_id.clone(), turn_id(), "hi".to_string())
        .expect("start");
    let _ = collect_until_terminal(&mut h.events).await;

    let answer = client_response_for(&h.handle, "terminal/create");
    assert_eq!(
        answer
            .get("error")
            .and_then(|error| error.get("code"))
            .cloned(),
        Some(json!(-32601)),
        "an unstated tool policy must not silently hand out a host terminal: {answer}"
    );
}

/// The same omission must also withhold the advertised client capabilities, otherwise an agent
/// plans around a host shell and file reader that can never run.
#[tokio::test]
async fn a_client_that_never_chose_a_tool_policy_advertises_no_host_capabilities() {
    let (transport, handle) = replay_transport(ReplayScript::default());
    let workspace = tempfile::tempdir().expect("workspace");
    let options = AcpRuntimeOptions::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderSessionId::parse("session-1").expect("session"),
        ProviderInstanceId::parse("generic").expect("instance"),
        crate::primitives::canonicalize_workspace(workspace.path()).expect("cwd"),
    );
    let _runtime = AcpSessionRuntime::connect(options, transport, None)
        .await
        .expect("runtime");

    let initialize = handle
        .sent_frames()
        .into_iter()
        .find(|frame| frame.get("method").and_then(serde_json::Value::as_str) == Some("initialize"))
        .expect("initialize frame");
    assert_eq!(
        initialize["params"]["clientCapabilities"]["terminal"],
        json!(false)
    );
    assert_eq!(
        initialize["params"]["clientCapabilities"]["fs"]["readTextFile"],
        json!(false)
    );
}
