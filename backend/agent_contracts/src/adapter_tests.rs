use super::*;
use crate::extensions::{PromptPackInput, PromptPacker, StandardPromptPacker};
use crate::provider::ProviderHealthState;
use chrono::Utc;
use futures_executor::block_on;

struct DummySession {
    instance_id: ProviderInstanceId,
    session_id: ProviderSessionId,
    caps: ProviderCapabilities,
}

#[async_trait]
impl ProviderSession for DummySession {
    fn instance_id(&self) -> &ProviderInstanceId {
        &self.instance_id
    }

    fn driver_kind(&self) -> DriverKind {
        DriverKind::GenericAcp
    }

    fn provider_session_id(&self) -> &ProviderSessionId {
        &self.session_id
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        &self.caps
    }

    fn subscribe_events(&self) -> ProviderEventStream {
        Box::pin(EmptyStream)
    }

    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        Ok(ProviderThreadBinding {
            provider_thread_id: ProviderThreadId::parse(format!("pt:{}", input.thread_id))
                .expect("valid id"),
            driver: DriverKind::GenericAcp,
            instance_id: self.instance_id.clone(),
            native_thread_id: None,
            native_storage_root: None,
        })
    }

    async fn start_turn(&self, _input: StartTurnRequest) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn steer_turn(&self, _input: SteerTurnRequest) -> Result<(), ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "active_steering".to_string(),
            message: "not supported".to_string(),
        })
    }

    async fn interrupt_turn(&self, _input: InterruptTurnRequest) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn respond_runtime_request(
        &self,
        _input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        Ok(())
    }

    async fn rollback_thread(
        &self,
        _input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "conversation_rollback".to_string(),
            message: "not supported".to_string(),
        })
    }

    async fn fork_thread(
        &self,
        _input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        Err(ProviderError::UnsupportedCapability {
            capability: "native_fork".to_string(),
            message: "not supported".to_string(),
        })
    }

    async fn read_thread_snapshot(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        Ok(ProviderThreadSnapshot {
            binding: ProviderThreadBinding {
                provider_thread_id: provider_thread_id.clone(),
                driver: DriverKind::GenericAcp,
                instance_id: self.instance_id.clone(),
                native_thread_id: None,
                native_storage_root: None,
            },
            messages: Vec::new(),
            pending_requests: Vec::new(),
        })
    }

    async fn close(&self) -> Result<(), ProviderError> {
        Ok(())
    }
}

struct EmptyStream;

impl Stream for EmptyStream {
    type Item = Result<ProviderEvent, ProviderError>;

    fn poll_next(
        self: Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Ready(None)
    }
}

struct DummyAdapter;

#[async_trait]
impl ProviderAdapter for DummyAdapter {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::GenericAcp
    }

    async fn capabilities(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        Ok(ProviderCapabilities::default())
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        _mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        Ok(ProviderStatusSnapshot {
            instance_id: config.instance_id.clone(),
            driver: config.driver.clone(),
            display_name: config.display_name.clone(),
            enabled: config.enabled,
            installed: true,
            available: true,
            state: ProviderHealthState::Ready,
            auth_status: crate::provider::ProviderAuthStatus::Unknown,
            account_identifier: None,
            version: None,
            probed_version: None,
            probed_config_fingerprint: None,
            capabilities: ProviderCapabilities::default(),
            models: Vec::new(),
            models_retained: false,
            usage_limits: None,
            checked_at: Utc::now(),
            error_code: None,
            message: None,
            retryable: None,
            cooldown_until: None,
            model_verifications: Default::default(),
            last_probe_session: None,
        })
    }

    async fn discover_models(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        Ok(Vec::new())
    }

    async fn open_session(
        &self,
        input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        Ok(Box::new(DummySession {
            instance_id: input.instance_config.instance_id,
            session_id: input.provider_session_id,
            caps: ProviderCapabilities::default(),
        }))
    }
}

#[test]
fn session_teardown_hooks_default_to_a_safe_no_op() {
    let session = DummySession {
        instance_id: ProviderInstanceId::parse("acp-a").expect("valid id"),
        session_id: ProviderSessionId::parse("ps-1").expect("valid session id"),
        caps: ProviderCapabilities::default(),
    };
    block_on(async {
        // A driver that declares nothing must report "not deleted" rather than claiming success,
        // and must report its (absent) child process as already reaped.
        assert!(!session.delete_session().await.expect("delete"));
        assert!(
            session
                .wait_for_process_exit(std::time::Duration::from_millis(1))
                .await
        );
    });
}

#[test]
fn provider_adapter_and_session_traits_compose_end_to_end() {
    let adapter: Box<dyn ProviderAdapter> = Box::new(DummyAdapter);
    let id_a = ProviderInstanceId::parse("acp-a").expect("valid id");
    let id_b = ProviderInstanceId::parse("acp-b").expect("valid id");
    let cfg_a = ProviderInstanceConfig::new(id_a.clone(), DriverKind::GenericAcp);
    let cfg_b = ProviderInstanceConfig::new(id_b.clone(), DriverKind::GenericAcp);

    block_on(async {
        let plan = adapter
            .plan_selection_transition(SelectionTransitionRequest {
                from_instance: cfg_a.clone(),
                to_instance: cfg_b,
                from_selection: ModelSelection {
                    instance_id: id_a.clone(),
                    model: "default".to_string(),
                    options: BTreeMap::new(),
                },
                to_selection: ModelSelection {
                    instance_id: id_b,
                    model: "default".to_string(),
                    options: BTreeMap::new(),
                },
            })
            .await
            .expect("transition plan");
        assert_eq!(plan.strategy, SelectionTransitionStrategy::PortableHandoff);

        let session = adapter
            .open_session(OpenSessionRequest {
                thread_id: ThreadId::parse("t-1").expect("valid thread id"),
                provider_session_id: ProviderSessionId::parse("ps-1").expect("valid session id"),
                instance_config: cfg_a,
                storage_layout: StorageLayout::AuthOverlay,
                cwd: "/tmp/ws".to_string(),
                extra_roots: Vec::new(),
                permission_mode: PermissionMode::Supervised,
                interaction_mode: InteractionMode::Default,
                model_selection: None,
                resume_native_thread_id: None,
                execution_mode: None,
            })
            .await
            .expect("open session");

        let binding = session
            .ensure_thread(EnsureThreadRequest {
                thread_id: ThreadId::parse("t-1").expect("valid thread id"),
                title: Some("Test".to_string()),
                model_selection: ModelSelection {
                    instance_id: id_a,
                    model: "default".to_string(),
                    options: BTreeMap::new(),
                },
                permission_mode: PermissionMode::Supervised,
                interaction_mode: InteractionMode::Default,
                existing_binding: None,
                force_new_native_thread: false,
            })
            .await
            .expect("ensure thread");

        let packed = StandardPromptPacker.pack(&PromptPackInput {
            raw_user_input: "Hello".to_string(),
            interaction_mode: InteractionMode::Default,
            handoff_context: None,
            app_context: Vec::new(),
        });
        session
            .start_turn(StartTurnRequest {
                thread_id: ThreadId::parse("t-1").expect("valid thread id"),
                turn_id: TurnId::parse("turn-1").expect("valid turn id"),
                binding,
                message: TurnMessageInput {
                    message_id: MessageId::parse("msg-1").expect("valid message id"),
                    packed_prompt: packed,
                    attachments: Vec::new(),
                },
                model_selection: ModelSelection {
                    instance_id: session.instance_id().clone(),
                    model: "default".to_string(),
                    options: BTreeMap::new(),
                },
                permission_mode: PermissionMode::Supervised,
                interaction_mode: InteractionMode::Default,
                resume: false,
                continuation: false,
            })
            .await
            .expect("start turn");

        assert!(!session
            .has_pending_background_work(
                &ProviderThreadId::parse("pt:t-1").expect("valid provider thread id")
            )
            .await
            .expect("check background work"));
        session.close().await.expect("close session");
    });
}

#[test]
fn open_session_request_defaults_to_a_persistent_session() {
    let request: OpenSessionRequest = serde_json::from_value(serde_json::json!({
        "thread_id": "thread-1",
        "provider_session_id": "session-1",
        "instance_config": {
            "instance_id": "codex-main",
            "driver": "codex"
        },
        "cwd": "/tmp/workspace"
    }))
    .expect("legacy open-session request must deserialize");

    assert_eq!(request.execution_mode, None);
    assert!(
        !request.is_ephemeral(),
        "an existing caller must keep today's persistent behaviour"
    );
}

#[test]
fn a_one_shot_request_reads_as_ephemeral() {
    let mut request: OpenSessionRequest = serde_json::from_value(serde_json::json!({
        "thread_id": "thread-1",
        "provider_session_id": "session-1",
        "instance_config": {
            "instance_id": "codex-main",
            "driver": "codex"
        },
        "cwd": "/tmp/workspace",
        "execution_mode": { "mode": "one_shot" }
    }))
    .expect("one-shot request");

    assert!(request.is_ephemeral());
    request.execution_mode = Some(AgentExecutionMode::ScopedEphemeral {
        scope_key: "batch-1".to_string(),
    });
    assert!(request.is_ephemeral());
    request.execution_mode = Some(AgentExecutionMode::Persistent {
        context_key: "ctx".to_string(),
        replay: false,
        restore_only: false,
    });
    assert!(!request.is_ephemeral());
}
