use std::sync::Arc;
use std::time::Duration;

use agent_contracts::adapter::{
    EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest, ProviderSession, RollbackTarget,
    RollbackThreadRequest, SteerTurnRequest, TurnMessageInput,
};
use agent_contracts::{
    ApprovalDecision, DriverKind, MessageId, ModelSelection, PackedPrompt, PermissionMode,
    ProviderError, ProviderInstanceConfig, ProviderInstanceId, ProviderSessionId, ProviderThreadId,
    RuntimeRequestResponse, StartTurnRequest, ThreadId, TurnId,
};

use super::GenericAcpSession;
use crate::acp::{
    replay_transport, AcpRuntimeOptions, AcpSessionRuntime, ReplayHandle, ReplayScript,
};
use crate::primitives::AdapterRuntime;

async fn session() -> (GenericAcpSession, tempfile::TempDir) {
    let (session, workspace, _handle) = session_with_handle().await;
    (session, workspace)
}

/// Same fixture as [`session`], but keeps the replay handle so a test can assert on the exact
/// frames the client sent.
async fn session_with_handle() -> (GenericAcpSession, tempfile::TempDir, ReplayHandle) {
    let workspace = tempfile::tempdir().expect("workspace");
    let cwd = crate::primitives::canonicalize_workspace(workspace.path()).expect("cwd");
    let (transport, handle) = replay_transport(ReplayScript::default());
    let options = AcpRuntimeOptions::new(
        ThreadId::parse("thread-1").expect("thread"),
        ProviderSessionId::parse("session-1").expect("session"),
        ProviderInstanceId::parse("generic-one").expect("instance"),
        cwd.clone(),
    );
    let runtime = AcpSessionRuntime::connect(options, transport, None)
        .await
        .expect("runtime");
    let session_id = runtime
        .new_session(cwd.clone())
        .await
        .expect("session")
        .session_id;
    let mut config = ProviderInstanceConfig::new(
        ProviderInstanceId::parse("generic-one").expect("instance"),
        DriverKind::GenericAcp,
    );
    config.driver_config = Some(serde_json::json!({"command": "true"}));
    let adapter =
        AdapterRuntime::new(config, super::super::generic_capabilities()).expect("adapter");
    (
        GenericAcpSession::new(Arc::new(runtime), adapter, cwd, session_id),
        workspace,
        handle,
    )
}

fn count_sent(handle: &ReplayHandle, method: &str) -> usize {
    handle
        .sent_frames()
        .iter()
        .filter(|frame| frame.get("method").and_then(serde_json::Value::as_str) == Some(method))
        .count()
}

fn binding() -> agent_contracts::ProviderThreadBinding {
    agent_contracts::ProviderThreadBinding {
        provider_thread_id: ProviderThreadId::parse("replay-session").expect("thread"),
        driver: DriverKind::GenericAcp,
        instance_id: ProviderInstanceId::parse("generic-one").expect("instance"),
        native_thread_id: Some("replay-session".to_string()),
        native_storage_root: None,
    }
}

#[tokio::test]
async fn exposes_session_identity_and_capabilities() {
    let (session, _workspace) = session().await;
    assert_eq!(session.instance_id().as_str(), "generic-one");
    assert_eq!(session.driver_kind(), DriverKind::GenericAcp);
    assert_eq!(session.provider_session_id().as_str(), "session-1");
    assert!(session.capabilities().supports_streaming);
}

#[tokio::test]
async fn ensure_thread_reuses_matching_binding() {
    let (session, _workspace) = session().await;
    let existing = binding();
    let thread = session
        .ensure_thread(EnsureThreadRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            title: None,
            model_selection: ModelSelection {
                instance_id: ProviderInstanceId::parse("generic-one").expect("instance"),
                model: "Default".to_string(),
                options: Default::default(),
            },
            permission_mode: PermissionMode::Supervised,
            interaction_mode: agent_contracts::provider::InteractionMode::default(),
            existing_binding: Some(existing.clone()),
            force_new_native_thread: false,
        })
        .await
        .expect("binding");
    assert_eq!(thread.native_thread_id, existing.native_thread_id);
}

/// `open_session` already created the one native session, so `ensure_thread` must adopt it
/// instead of creating a second one. A second session would be orphaned: teardown deletes only
/// the id the session slot holds, leaving an undeletable row in the agent's own history.
#[tokio::test]
async fn ensure_thread_adopts_the_session_open_session_already_created() {
    let (session, _workspace, handle) = session_with_handle().await;
    let before = count_sent(&handle, "session/new");
    assert_eq!(before, 1, "the fixture must start with exactly one session");

    let binding = session
        .ensure_thread(EnsureThreadRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            title: None,
            model_selection: ModelSelection {
                instance_id: ProviderInstanceId::parse("generic-one").expect("instance"),
                model: "Default".to_string(),
                options: Default::default(),
            },
            permission_mode: PermissionMode::Supervised,
            interaction_mode: agent_contracts::provider::InteractionMode::default(),
            existing_binding: None,
            force_new_native_thread: false,
        })
        .await
        .expect("binding");

    assert_eq!(
        count_sent(&handle, "session/new"),
        before,
        "ensure_thread must not create a second native session"
    );
    assert_eq!(binding.native_thread_id.as_deref(), Some("replay-session"));
}

/// An explicit `force_new_native_thread` still opens a fresh native session.
#[tokio::test]
async fn ensure_thread_opens_a_new_session_when_forced() {
    let (session, _workspace, handle) = session_with_handle().await;
    let before = count_sent(&handle, "session/new");

    session
        .ensure_thread(EnsureThreadRequest {
            thread_id: ThreadId::parse("thread-1").expect("thread"),
            title: None,
            model_selection: ModelSelection {
                instance_id: ProviderInstanceId::parse("generic-one").expect("instance"),
                model: "Default".to_string(),
                options: Default::default(),
            },
            permission_mode: PermissionMode::Supervised,
            interaction_mode: agent_contracts::provider::InteractionMode::default(),
            existing_binding: None,
            force_new_native_thread: true,
        })
        .await
        .expect("binding");

    assert_eq!(count_sent(&handle, "session/new"), before + 1);
}

#[tokio::test]
async fn read_snapshot_is_empty_but_identifies_thread() {
    let (session, _workspace) = session().await;
    let thread_id = ProviderThreadId::parse("replay-session").expect("thread");
    let snapshot = session
        .read_thread_snapshot(&thread_id)
        .await
        .expect("snapshot");
    assert!(snapshot.messages.is_empty());
    assert!(snapshot.pending_requests.is_empty());
    assert_eq!(snapshot.binding.provider_thread_id, thread_id);
}

#[tokio::test]
async fn unsupported_capabilities_are_reported_honestly() {
    let (session, _workspace) = session().await;
    assert!(matches!(
        session
            .steer_turn(SteerTurnRequest {
                thread_id: ThreadId::parse("thread-1").expect("thread"),
                binding: binding(),
                provider_turn_id: agent_contracts::ProviderTurnId::parse("p-turn").expect("turn"),
                message: TurnMessageInput {
                    message_id: MessageId::parse("m-1").expect("message"),
                    packed_prompt: PackedPrompt {
                        text: "hi".to_string(),
                        inline_context_len: 0,
                        raw_user_input: "hi".to_string(),
                    },
                    attachments: Vec::new(),
                },
                model_selection: None,
            })
            .await,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
    assert!(matches!(
        session
            .fork_thread(ForkThreadRequest {
                source_binding: binding(),
                provider_turn_id: None,
                target_thread_id: ThreadId::parse("thread-2").expect("thread"),
                model_selection: None,
            })
            .await,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
    assert!(matches!(
        session
            .rollback_thread(RollbackThreadRequest {
                binding: binding(),
                target: RollbackTarget::ThreadStart,
            })
            .await,
        Err(ProviderError::UnsupportedCapability { .. })
    ));
}

#[tokio::test]
async fn responds_to_unknown_request_with_validation_error() {
    let (session, _workspace) = session().await;
    let error = session
        .respond_runtime_request(RuntimeRequestResponse {
            request_id: agent_contracts::RuntimeRequestId::parse("missing").expect("request"),
            decision: Some(ApprovalDecision::Accept),
            option_id: None,
            feedback: None,
            answers: None,
        })
        .await
        .expect_err("rejected");
    assert!(matches!(error, ProviderError::Validation { .. }));
}

#[tokio::test]
async fn start_turn_requires_active_runtime_then_closes() {
    let (session, _workspace) = session().await;
    let input = StartTurnRequest {
        thread_id: ThreadId::parse("thread-1").expect("thread"),
        turn_id: TurnId::parse("turn-1").expect("turn"),
        binding: binding(),
        message: TurnMessageInput {
            message_id: MessageId::parse("m-1").expect("message"),
            packed_prompt: PackedPrompt {
                text: "hello".to_string(),
                inline_context_len: 0,
                raw_user_input: "hello".to_string(),
            },
            attachments: Vec::new(),
        },
        model_selection: ModelSelection {
            instance_id: ProviderInstanceId::parse("generic-one").expect("instance"),
            model: "Default".to_string(),
            options: Default::default(),
        },
        permission_mode: PermissionMode::Supervised,
        interaction_mode: agent_contracts::provider::InteractionMode::default(),
        resume: false,
        continuation: false,
    };
    session.start_turn(input).await.expect("turn started");
    tokio::time::sleep(Duration::from_millis(50)).await;
    session.close().await.expect("close");
}

#[tokio::test]
async fn interrupt_without_active_turn_is_rejected() {
    let (session, _workspace) = session().await;
    let error = session
        .interrupt_turn(InterruptTurnRequest {
            binding: binding(),
            provider_turn_id: agent_contracts::ProviderTurnId::parse("p-turn").expect("turn"),
            request_runtime_restart: false,
        })
        .await
        .expect_err("no active turn");
    assert!(matches!(error, ProviderError::Validation { .. }));
}
