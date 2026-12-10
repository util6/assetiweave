use std::{collections::VecDeque, sync::Mutex, time::Duration};

use agent_client_protocol::schema::v1::{
    ContentBlock, SessionConfigOption, SessionNotification, StopReason,
};
use agent_contracts::{
    provider::InteractionMode, EnsureThreadRequest, ForkThreadRequest, MessageId, ModelSelection,
    PackedPrompt, PermissionMode, ProviderError, ProviderEvent, ProviderThreadId, RollbackTarget,
    RollbackThreadRequest, RuntimeRequestId, RuntimeRequestResponse, StartTurnRequest,
    SteerTurnRequest, ThreadId, TurnId, TurnMessageInput, TurnTerminalStatus,
};
use chrono::{TimeZone as _, Utc};
use futures::StreamExt as _;
use serde_json::json;

use super::{super::acp_flavor::capabilities_for_version, *};

#[derive(Default)]
struct FakeState {
    initialized: Vec<AntigravityClientInfo>,
    new_requests: Vec<AntigravityNewSessionRequest>,
    resumed: Vec<AntigravityResumeSessionRequest>,
    prompts: Vec<(String, Vec<ContentBlock>)>,
    cancelled: Vec<String>,
    modes: Vec<(String, String)>,
    configs: Vec<(String, String, String)>,
    permissions: Vec<AntigravityPermissionResponse>,
    closed: Vec<String>,
    shutdowns: usize,
    scripted: VecDeque<ScriptedPrompt>,
}

struct ScriptedPrompt {
    result: Result<StopReason, ProviderError>,
    updates: Vec<SessionNotification>,
}

struct FakeTransport {
    native: AntigravityNativeSession,
    state: Mutex<FakeState>,
}

impl FakeTransport {
    fn new() -> Self {
        Self {
            native: native_session(),
            state: Mutex::new(FakeState::default()),
        }
    }

    fn script(&self, result: Result<StopReason, ProviderError>, updates: Vec<SessionNotification>) {
        self.state
            .lock()
            .expect("state")
            .scripted
            .push_back(ScriptedPrompt { result, updates });
    }

    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().expect("state")
    }
}

fn native_session() -> AntigravityNativeSession {
    let config_options: Vec<SessionConfigOption> = serde_json::from_value(json!([
        {
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": "gemini-3-flash",
            "options": [
                { "value": "gemini-3-flash", "name": "Gemini 3 Flash" },
                { "value": "claude-sonnet-4", "name": "Claude Sonnet 4" }
            ]
        },
        {
            "id": "thought_level",
            "name": "Thinking",
            "category": "thought_level",
            "type": "select",
            "currentValue": "low",
            "options": [
                { "value": "low", "name": "Low" },
                { "value": "high", "name": "High" }
            ]
        }
    ]))
    .expect("config options");
    AntigravityNativeSession {
        session_id: "native-1".to_string(),
        config_options,
        available_modes: vec!["default".to_string(), "auto".to_string()],
    }
}

#[async_trait]
impl AntigravityTransport for FakeTransport {
    async fn initialize(
        &self,
        client_info: AntigravityClientInfo,
    ) -> Result<AntigravityHandshake, ProviderError> {
        self.state().initialized.push(client_info);
        Ok(AntigravityHandshake::default())
    }

    async fn new_session(
        &self,
        request: AntigravityNewSessionRequest,
    ) -> Result<AntigravityNativeSession, ProviderError> {
        self.state().new_requests.push(request);
        Ok(self.native.clone())
    }

    async fn resume_session(
        &self,
        request: AntigravityResumeSessionRequest,
    ) -> Result<AntigravityNativeSession, ProviderError> {
        self.state().resumed.push(request);
        Ok(self.native.clone())
    }

    async fn prompt(
        &self,
        session_id: &str,
        blocks: Vec<ContentBlock>,
        updates: AntigravityUpdateSink,
    ) -> Result<StopReason, ProviderError> {
        let scripted = {
            let mut state = self.state();
            state.prompts.push((session_id.to_string(), blocks));
            state.scripted.pop_front()
        };
        let scripted = scripted.unwrap_or(ScriptedPrompt {
            result: Ok(StopReason::EndTurn),
            updates: Vec::new(),
        });
        for update in scripted.updates {
            updates(update);
        }
        scripted.result
    }

    async fn cancel(&self, session_id: &str) -> Result<(), ProviderError> {
        self.state().cancelled.push(session_id.to_string());
        Ok(())
    }

    async fn set_session_mode(&self, session_id: &str, mode: &str) -> Result<(), ProviderError> {
        self.state()
            .modes
            .push((session_id.to_string(), mode.to_string()));
        Ok(())
    }

    async fn set_config_option(
        &self,
        session_id: &str,
        config_id: &str,
        value: &str,
    ) -> Result<(), ProviderError> {
        self.state().configs.push((
            session_id.to_string(),
            config_id.to_string(),
            value.to_string(),
        ));
        Ok(())
    }

    async fn respond_permission(
        &self,
        response: AntigravityPermissionResponse,
    ) -> Result<(), ProviderError> {
        self.state().permissions.push(response);
        Ok(())
    }

    async fn close_session(&self, session_id: &str) -> Result<(), ProviderError> {
        self.state().closed.push(session_id.to_string());
        Ok(())
    }

    async fn shutdown(&self) {
        self.state().shutdowns += 1;
    }
}

fn instance_id() -> ProviderInstanceId {
    ProviderInstanceId::parse("antigravity-work").expect("instance")
}

fn session(transport: &std::sync::Arc<FakeTransport>) -> AntigravitySession {
    AntigravitySession::new(
        AntigravitySessionOptions {
            instance_id: instance_id(),
            provider_session_id: ProviderSessionId::parse("provider-session-1").expect("session"),
            capabilities: capabilities_for_version(true, Some("1.5.1")),
            runtime_version: Some("1.5.1".to_string()),
            cwd: std::path::PathBuf::from("/tmp/work"),
            extra_roots: vec![std::path::PathBuf::from("/tmp/extra")],
            profile_root: std::path::PathBuf::from("/tmp/profile"),
            default_model: None,
        },
        std::sync::Arc::clone(transport) as std::sync::Arc<dyn AntigravityTransport>,
        None,
    )
}

fn model_selection(model: &str) -> ModelSelection {
    ModelSelection {
        instance_id: instance_id(),
        model: model.to_string(),
        options: Default::default(),
    }
}

fn message(text: &str) -> TurnMessageInput {
    TurnMessageInput {
        message_id: MessageId::parse("message-1").expect("message"),
        packed_prompt: PackedPrompt {
            text: text.to_string(),
            inline_context_len: 0,
            raw_user_input: text.to_string(),
        },
        attachments: Vec::new(),
    }
}

async fn ensure(
    session: &AntigravitySession,
    existing: bool,
) -> agent_contracts::ProviderThreadBinding {
    let binding = if existing {
        Some(agent_contracts::ProviderThreadBinding {
            provider_thread_id: ProviderThreadId::parse("thread-provider-1").expect("provider"),
            driver: agent_contracts::DriverKind::Antigravity,
            instance_id: instance_id(),
            native_thread_id: Some("native-1".to_string()),
            native_storage_root: None,
        })
    } else {
        None
    };
    session
        .ensure_thread(EnsureThreadRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            title: None,
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            existing_binding: binding,
            force_new_native_thread: false,
        })
        .await
        .expect("ensure thread")
}

async fn next_event(stream: &mut agent_contracts::ProviderEventStream) -> ProviderEvent {
    tokio::time::timeout(Duration::from_secs(2), stream.next())
        .await
        .expect("event timeout")
        .expect("event stream")
        .expect("provider event")
}

async fn collect_until_terminal(
    stream: &mut agent_contracts::ProviderEventStream,
) -> Vec<ProviderEvent> {
    let mut events = Vec::new();
    loop {
        let event = next_event(stream).await;
        let terminal = matches!(event, ProviderEvent::TurnTerminal { .. });
        events.push(event);
        if terminal {
            return events;
        }
    }
}

fn text_notification(text: &str) -> SessionNotification {
    serde_json::from_value(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": { "type": "text", "text": text }
        }
    }))
    .expect("notification")
}

#[tokio::test]
async fn ensure_thread_resumes_native_sessions_and_applies_selection() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);
    let mut events = session.subscribe_events();
    let binding = session
        .ensure_thread(EnsureThreadRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            title: None,
            model_selection: model_selection("claude-sonnet-4"),
            permission_mode: PermissionMode::Auto,
            interaction_mode: InteractionMode::Default,
            existing_binding: Some(agent_contracts::ProviderThreadBinding {
                provider_thread_id: ProviderThreadId::parse("thread-provider-1").expect("provider"),
                driver: agent_contracts::DriverKind::Antigravity,
                instance_id: instance_id(),
                native_thread_id: Some("native-1".to_string()),
                native_storage_root: None,
            }),
            force_new_native_thread: false,
        })
        .await
        .expect("ensure thread");
    assert_eq!(binding.native_thread_id.as_deref(), Some("native-1"));
    assert_eq!(
        binding.provider_thread_id,
        ProviderThreadId::parse("thread-provider-1").expect("provider")
    );
    assert_eq!(binding.instance_id, instance_id());
    assert_eq!(binding.native_storage_root.as_deref(), Some("/tmp/profile"));
    assert_eq!(transport.state().resumed.len(), 1);
    assert_eq!(transport.state().resumed[0].session_id, "native-1");
    assert_eq!(
        transport.state().configs,
        vec![(
            "native-1".to_string(),
            "model".to_string(),
            "claude-sonnet-4".to_string()
        )]
    );
    assert_eq!(
        transport.state().modes,
        vec![("native-1".to_string(), "auto".to_string())]
    );
    assert!(matches!(
        next_event(&mut events).await,
        ProviderEvent::ThreadBound { native_thread_id, .. }
            if native_thread_id.as_deref() == Some("native-1")
    ));
}

#[tokio::test]
async fn ensure_thread_force_new_opens_a_fresh_native_session() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);
    let binding = session
        .ensure_thread(EnsureThreadRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            title: None,
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            existing_binding: Some(agent_contracts::ProviderThreadBinding {
                provider_thread_id: ProviderThreadId::parse("thread-provider-1").expect("provider"),
                driver: agent_contracts::DriverKind::Antigravity,
                instance_id: instance_id(),
                native_thread_id: Some("native-old".to_string()),
                native_storage_root: None,
            }),
            force_new_native_thread: true,
        })
        .await
        .expect("ensure thread");
    assert_eq!(transport.state().new_requests.len(), 1);
    assert!(transport.state().resumed.is_empty());
    assert_eq!(
        transport.state().new_requests[0].extra_roots,
        vec![std::path::PathBuf::from("/tmp/extra")]
    );
    assert_eq!(binding.native_thread_id.as_deref(), Some("native-1"));
}

#[tokio::test]
async fn start_turn_projects_text_before_the_terminal_event() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    transport.script(
        Ok(StopReason::EndTurn),
        vec![text_notification("hello "), text_notification("world")],
    );
    let session = session(&transport);
    let binding = ensure(&session, false).await;
    let mut events = session.subscribe_events();
    session
        .start_turn(StartTurnRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            turn_id: TurnId::parse("turn-1").expect("turn"),
            binding,
            message: message("hello prompt"),
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            resume: false,
            continuation: false,
        })
        .await
        .expect("start turn");
    let events = collect_until_terminal(&mut events).await;
    assert!(matches!(
        &events[0],
        ProviderEvent::TurnStarted { model, .. }
            if model.as_deref() == Some("Default")
    ));
    assert!(matches!(
        &events[1],
        ProviderEvent::TextDelta { delta, .. } if delta == "hello "
    ));
    assert!(matches!(
        &events[2],
        ProviderEvent::TextDelta { delta, .. } if delta == "world"
    ));
    assert!(matches!(
        &events[3],
        ProviderEvent::TextCompleted { full_text, .. } if full_text == "hello world"
    ));
    assert!(matches!(
        &events[4],
        ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Completed,
            error: None,
            ..
        }
    ));
    let prompts = &transport.state().prompts;
    assert_eq!(prompts.len(), 1);
    let ContentBlock::Text(text) = &prompts[0].1[0] else {
        panic!("expected text block");
    };
    assert_eq!(text.text, "hello prompt");
}

#[tokio::test]
async fn running_subagents_become_background_work_without_closing_the_parent_turn() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let subagent_batch: SessionNotification = serde_json::from_value(json!({
        "sessionId": "native-1",
        "update": {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-1",
            "title": "Run invoke_subagent?",
            "kind": "other",
            "status": "in_progress",
            "rawInput": {
                "Subagents": [
                    { "Role": "researcher", "Prompt": "Inspect the repository" }
                ]
            }
        }
    }))
    .expect("notification");
    transport.script(Ok(StopReason::EndTurn), vec![subagent_batch]);
    let session = session(&transport);
    let binding = ensure(&session, false).await;
    let mut events = session.subscribe_events();
    session
        .start_turn(StartTurnRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            turn_id: TurnId::parse("turn-1").expect("turn"),
            binding,
            message: message("delegate"),
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            resume: false,
            continuation: false,
        })
        .await
        .expect("start turn");
    let events = collect_until_terminal(&mut events).await;
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::SubagentUpdated {
            role,
            status: agent_contracts::SubagentStatus::Running,
            ..
        } if role == "researcher"
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ProviderEvent::BackgroundWorkUpdated {
            pending_count: 1,
            ..
        }
    )));
    assert!(matches!(
        events.last(),
        Some(ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Completed,
            ..
        })
    ));
    assert!(!session
        .has_pending_background_work(&ProviderThreadId::parse("native-1").expect("thread"))
        .await
        .expect("pending work"));
}

#[tokio::test]
async fn transport_usage_limit_becomes_a_structured_failed_terminal() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let resets_at = Utc
        .with_ymd_and_hms(2026, 11, 26, 18, 0, 0)
        .single()
        .expect("time");
    transport.script(
        Err(ProviderError::UsageLimit {
            resets_at: Some(resets_at),
            message: "quota".to_string(),
            code: Some("QUOTA_EXHAUSTED".to_string()),
            verification_url: None,
        }),
        Vec::new(),
    );
    let session = session(&transport);
    let binding = ensure(&session, false).await;
    let mut events = session.subscribe_events();
    session
        .start_turn(StartTurnRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            turn_id: TurnId::parse("turn-1").expect("turn"),
            binding,
            message: message("expensive"),
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            resume: false,
            continuation: false,
        })
        .await
        .expect("start turn");
    let events = collect_until_terminal(&mut events).await;
    match events.last() {
        Some(ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Failed,
            error:
                Some(ProviderError::UsageLimit {
                    resets_at: actual, ..
                }),
            ..
        }) => assert_eq!(*actual, Some(resets_at)),
        other => panic!("unexpected terminal event: {other:?}"),
    }
}

#[tokio::test]
async fn interrupt_forwards_cancel_and_projects_the_cancelled_terminal() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    transport.script(Ok(StopReason::Cancelled), Vec::new());
    let session = session(&transport);
    let binding = ensure(&session, false).await;
    let mut events = session.subscribe_events();
    session
        .start_turn(StartTurnRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            turn_id: TurnId::parse("turn-1").expect("turn"),
            binding: binding.clone(),
            message: message("wait"),
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            resume: false,
            continuation: false,
        })
        .await
        .expect("start turn");
    session
        .interrupt_turn(InterruptTurnRequest {
            binding,
            provider_turn_id: agent_contracts::ProviderTurnId::parse("turn-1").expect("turn"),
            request_runtime_restart: false,
        })
        .await
        .expect("interrupt");
    assert_eq!(transport.state().cancelled, vec!["native-1".to_string()]);
    let events = collect_until_terminal(&mut events).await;
    assert!(matches!(
        events.last(),
        Some(ProviderEvent::TurnTerminal {
            status: TurnTerminalStatus::Cancelled,
            ..
        })
    ));
}

#[tokio::test]
async fn unsafe_or_unsupported_operations_report_honest_errors() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);
    let binding = ensure(&session, false).await;
    assert!(matches!(
        session
            .rollback_thread(RollbackThreadRequest {
                binding: binding.clone(),
                target: RollbackTarget::ThreadStart,
            })
            .await,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
    assert!(matches!(
        session
            .fork_thread(ForkThreadRequest {
                source_binding: binding.clone(),
                provider_turn_id: None,
                target_thread_id: ThreadId::parse("thread-2").expect("thread"),
                model_selection: None,
            })
            .await,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
    assert!(matches!(
        session
            .read_thread_snapshot(&ProviderThreadId::parse("native-1").expect("thread"))
            .await,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
}

#[tokio::test]
async fn steering_is_only_offered_with_a_release_that_supports_it() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = AntigravitySession::new(
        AntigravitySessionOptions {
            instance_id: instance_id(),
            provider_session_id: ProviderSessionId::parse("provider-session-1").expect("session"),
            capabilities: capabilities_for_version(true, Some("1.4.9")),
            runtime_version: Some("1.4.9".to_string()),
            cwd: std::path::PathBuf::from("/tmp/work"),
            extra_roots: Vec::new(),
            profile_root: std::path::PathBuf::from("/tmp/profile"),
            default_model: None,
        },
        std::sync::Arc::clone(&transport) as std::sync::Arc<dyn AntigravityTransport>,
        None,
    );
    let binding = ensure(&session, false).await;
    assert!(matches!(
        session
            .steer_turn(SteerTurnRequest {
                thread_id: ThreadId::parse("thread-1").expect("thread"),
                binding,
                provider_turn_id: agent_contracts::ProviderTurnId::parse("turn-1").expect("turn"),
                message: message("steer"),
                model_selection: None,
            })
            .await,
        Err(ProviderError::UnsupportedCapability { capability, .. })
            if capability == "supports_active_steering"
    ));
}

#[tokio::test]
async fn runtime_responses_forward_permission_decisions_and_reject_questionnaires() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);
    ensure(&session, false).await;
    let mut events = session.subscribe_events();
    session
        .respond_runtime_request(RuntimeRequestResponse {
            request_id: RuntimeRequestId::parse("request-1").expect("request"),
            decision: Some(agent_contracts::ApprovalDecision::Accept),
            option_id: None,
            feedback: Some("ok".to_string()),
            answers: None,
        })
        .await
        .expect("respond");
    assert_eq!(transport.state().permissions.len(), 1);
    assert_eq!(
        transport.state().permissions[0],
        AntigravityPermissionResponse {
            request_id: "request-1".to_string(),
            option_id: Some("accept".to_string()),
            feedback: Some("ok".to_string()),
        }
    );
    assert!(matches!(
        next_event(&mut events).await,
        ProviderEvent::ApprovalResolved {
            decision: agent_contracts::ApprovalDecision::Accept,
            ..
        }
    ));
    let mut answers = std::collections::BTreeMap::new();
    answers.insert("question".to_string(), json!("answer"));
    assert!(matches!(
        session
            .respond_runtime_request(RuntimeRequestResponse {
                request_id: RuntimeRequestId::parse("request-2").expect("request"),
                decision: None,
                option_id: None,
                feedback: None,
                answers: Some(answers),
            })
            .await,
        Err(ProviderError::UnsupportedCapability { capability, .. })
            if capability == "supports_structured_questions"
    ));
}

#[tokio::test]
async fn close_is_idempotent_and_closes_the_native_session() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);
    ensure(&session, false).await;
    session.close().await.expect("close");
    session.close().await.expect("close again");
    assert_eq!(transport.state().closed, vec!["native-1".to_string()]);
    assert!(matches!(
        session
            .ensure_thread(EnsureThreadRequest {
                thread_id: ThreadId::parse("thread-1").expect("thread"),
                title: None,
                model_selection: model_selection("Default"),
                permission_mode: PermissionMode::Supervised,
                interaction_mode: InteractionMode::Default,
                existing_binding: None,
                force_new_native_thread: false,
            })
            .await,
        Err(ProviderError::SessionStopped { .. })
    ));
}

#[test]
fn prompt_blocks_keep_attachment_paths_visible() {
    let mut input = message("look");
    input.attachments.push(agent_contracts::ChatAttachment {
        id: "attachment-1".to_string(),
        kind: agent_contracts::ChatAttachmentKind::Image,
        name: "diagram.png".to_string(),
        mime_type: "image/png".to_string(),
        stored_path: "/tmp/diagram.png".to_string(),
        size_bytes: Some(12),
    });
    let blocks = prompt_blocks(&input);
    let ContentBlock::Text(text) = &blocks[0] else {
        panic!("expected text block");
    };
    assert!(text.text.contains("look"));
    assert!(text.text.contains("/tmp/diagram.png"));
    assert!(text.text.contains("image/png"));
}

#[tokio::test]
async fn start_turn_rejects_a_binding_from_another_instance() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);
    let binding = agent_contracts::ProviderThreadBinding {
        provider_thread_id: ProviderThreadId::parse("thread-provider-1").expect("provider"),
        driver: agent_contracts::DriverKind::Antigravity,
        instance_id: ProviderInstanceId::parse("other-instance").expect("instance"),
        native_thread_id: Some("native-1".to_string()),
        native_storage_root: None,
    };
    let error = session
        .start_turn(StartTurnRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            turn_id: TurnId::parse("turn-1").expect("turn"),
            binding,
            message: message("hello"),
            model_selection: model_selection("Default"),
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            resume: false,
            continuation: false,
        })
        .await
        .expect_err("instance mismatch");
    assert!(matches!(error, ProviderError::Validation { .. }));
}

/// The scratch directory may only be reclaimed once the child is really gone, so waiting for the
/// process must actually shut the transport down — reporting "already reaped" without asking the
/// transport would let a live child recreate files inside a directory that was just removed.
#[tokio::test]
async fn waiting_for_the_process_shuts_the_transport_down() {
    let transport = std::sync::Arc::new(FakeTransport::new());
    let session = session(&transport);

    assert!(
        session
            .wait_for_process_exit(Duration::from_millis(1))
            .await
    );
    assert_eq!(transport.state().shutdowns, 1);
}
