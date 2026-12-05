use super::*;
use chrono::Utc;

#[test]
fn command_and_ordered_event_envelopes_roundtrip_json() {
    let cmd_id = CommandId::parse("cmd-001").expect("valid command id");
    let thread_id = ThreadId::parse("thread-001").expect("valid thread id");
    let instance_id = ProviderInstanceId::parse("codex-main").expect("valid instance id");

    let command_env = CommandEnvelope {
        command_id: cmd_id.clone(),
        environment_id: Some(EnvironmentId::parse("env-local").expect("valid env id")),
        issued_at: Utc::now(),
        payload: ControlPlaneCommand::CreateThread {
            thread_id: thread_id.clone(),
            title: "Wave 0".to_string(),
            project_path: PortablePath::parse("~/code-space/assetiweave").expect("valid path"),
            model_selection: ModelSelection {
                instance_id: instance_id.clone(),
                model: "gpt-6-astra".to_string(),
                options: Default::default(),
            },
            permission_mode: PermissionMode::Supervised,
            interaction_mode: InteractionMode::Default,
            use_worktree: true,
            failover_pool_id: None,
        },
    };

    let cmd_json = serde_json::to_string(&command_env).expect("serialize command envelope");
    let cmd_decoded: CommandEnvelope =
        serde_json::from_str(&cmd_json).expect("deserialize command envelope");
    assert_eq!(cmd_decoded, command_env);

    let event_frame = StreamFrame::Event(OrderedEventEnvelope {
        sequence: 101,
        event_id: EventId::parse("evt-101").expect("valid event id"),
        thread_id: Some(thread_id.clone()),
        command_id: Some(cmd_id),
        occurred_at: Utc::now(),
        payload: ControlPlaneEvent::TurnSettled {
            thread_id,
            turn_id: TurnId::parse("turn-1").expect("valid turn id"),
            raw_user_input: "hello".to_string(),
            status: TurnTerminalStatus::Completed,
            usage: Some(TurnUsage {
                input_tokens: 100,
                output_tokens: 50,
                ..Default::default()
            }),
        },
    });

    let frame_json = serde_json::to_string(&event_frame).expect("serialize stream frame");
    let frame_decoded: StreamFrame =
        serde_json::from_str(&frame_json).expect("deserialize stream frame");
    assert_eq!(frame_decoded, event_frame);
}
