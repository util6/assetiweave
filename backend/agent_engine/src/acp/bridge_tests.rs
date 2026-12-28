use std::collections::BTreeMap;
use std::time::Duration;

use super::{answers_to_content, elicitation_questions, AcpBridge, InputChoice, PermissionChoice};
use agent_client_protocol::schema::v1::{
    CreateElicitationRequest, ElicitationFormMode, ElicitationSchema, ElicitationSessionScope,
    ElicitationUrlMode, PermissionOption, PermissionOptionKind, RequestPermissionRequest,
    SessionId, ToolCallUpdate, ToolCallUpdateFields,
};
use agent_contracts::{
    ApprovalDecision, ProviderEvent, RuntimeRequestId, RuntimeRequestResponse, ThreadId,
};

fn bridge() -> (
    AcpBridge,
    tokio::sync::mpsc::UnboundedReceiver<ProviderEvent>,
) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<ProviderEvent>();
    let temp = std::fs::canonicalize(std::env::temp_dir()).expect("temp");
    (
        AcpBridge::new(
            ThreadId::parse("thread-1").expect("thread"),
            tx,
            temp,
            BTreeMap::new(),
        ),
        rx,
    )
}

#[test]
fn maps_form_schema_to_questions() {
    let schema: ElicitationSchema = serde_json::from_value(serde_json::json!({
        "type": "object",
        "properties": {
            "name": {"type": "string", "title": "Name", "description": "Your name"},
            "color": {"type": "string", "enum": ["red", "blue"]}
        }
    }))
    .expect("schema");
    let request = CreateElicitationRequest::new(
        ElicitationFormMode::new(ElicitationSessionScope::new("session-1"), schema),
        "Need details",
    );
    let questions = elicitation_questions(&request);
    assert_eq!(questions.len(), 2);
    let color = questions
        .iter()
        .find(|question| question.id == "color")
        .expect("color");
    assert_eq!(color.options.len(), 2);
    assert!(color.options.iter().any(|option| option.label == "red"));
}

#[test]
fn maps_url_and_unknown_elicitations_to_freeform_questions() {
    let url = CreateElicitationRequest::new(
        ElicitationUrlMode::new(
            ElicitationSessionScope::new("session-1"),
            "elicitation-1",
            "https://example.test/auth",
        ),
        "Authorize",
    );
    let questions = elicitation_questions(&url);
    assert_eq!(questions.len(), 1);
    assert!(questions[0].question.contains("https://example.test/auth"));
}

#[test]
fn converts_answers_to_acp_content() {
    let answers = BTreeMap::from([
        ("text".to_string(), serde_json::json!("value")),
        ("flag".to_string(), serde_json::json!(true)),
        ("count".to_string(), serde_json::json!(3)),
        ("list".to_string(), serde_json::json!(["a", "b"])),
        ("ignored".to_string(), serde_json::json!(null)),
    ]);
    let content = answers_to_content(&answers);
    assert_eq!(content.len(), 4);
    assert!(content.contains_key("text"));
    assert!(!content.contains_key("ignored"));
}

#[tokio::test]
async fn permission_request_round_trips_selected_option() {
    let (bridge, mut events) = bridge();
    let request = RequestPermissionRequest::new(
        SessionId::new("session-1"),
        ToolCallUpdate::new(
            "tool-1",
            ToolCallUpdateFields::new()
                .title("Run tests")
                .raw_input(serde_json::json!({ "command": "aiwc conversation outline" })),
        ),
        vec![
            PermissionOption::new("allow-once", "Allow", PermissionOptionKind::AllowOnce),
            PermissionOption::new("reject", "Reject", PermissionOptionKind::RejectOnce),
        ],
    );
    let task = tokio::spawn({
        let bridge = bridge.clone();
        async move { bridge.request_permission(&request).await }
    });
    let event = tokio::time::timeout(Duration::from_secs(2), events.recv())
        .await
        .expect("event")
        .expect("event");
    let request_id = match event {
        ProviderEvent::ApprovalRequested {
            request_id,
            tool_name,
            command,
            raw_input,
            options,
            ..
        } => {
            assert_eq!(options.len(), 2);
            assert_eq!(tool_name.as_deref(), Some("Run tests"));
            assert_eq!(command.as_deref(), Some("aiwc conversation outline"));
            assert_eq!(
                raw_input
                    .as_ref()
                    .and_then(|v| v.get("command"))
                    .and_then(serde_json::Value::as_str),
                Some("aiwc conversation outline")
            );
            request_id
        }
        other => panic!("unexpected event: {other:?}"),
    };
    bridge
        .respond(RuntimeRequestResponse {
            request_id,
            decision: Some(ApprovalDecision::Accept),
            option_id: Some("allow-once".to_string()),
            feedback: None,
            answers: None,
        })
        .expect("respond");
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("task")
            .expect("join"),
        PermissionChoice::Selected("allow-once".to_string())
    );
}

#[tokio::test]
async fn cancelling_pending_requests_resolves_them() {
    let (bridge, mut events) = bridge();
    let request = RequestPermissionRequest::new(
        SessionId::new("session-1"),
        ToolCallUpdate::new("tool-1", ToolCallUpdateFields::new()),
        vec![PermissionOption::new(
            "allow",
            "Allow",
            PermissionOptionKind::AllowOnce,
        )],
    );
    let task = tokio::spawn({
        let bridge = bridge.clone();
        async move { bridge.request_permission(&request).await }
    });
    let _ = events.recv().await.expect("approval event");
    bridge.cancel_pending();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .expect("task")
            .expect("join"),
        PermissionChoice::Cancelled
    );
    let resolved = events.recv().await.expect("resolved event");
    assert!(matches!(
        resolved,
        ProviderEvent::ApprovalResolved {
            decision: ApprovalDecision::Cancel,
            ..
        }
    ));
}

#[tokio::test]
async fn unknown_response_is_rejected() {
    let (bridge, _events) = bridge();
    let error = bridge
        .respond(RuntimeRequestResponse {
            request_id: RuntimeRequestId::parse("missing").expect("request"),
            decision: None,
            option_id: None,
            feedback: None,
            answers: None,
        })
        .expect_err("must reject");
    assert!(error.to_string().contains("no pending runtime request"));
}

#[test]
fn input_choice_stores_answers() {
    let choice = InputChoice::Accept(BTreeMap::from([(
        "name".to_string(),
        serde_json::json!("Alice"),
    )]));
    match choice {
        InputChoice::Accept(answers) => assert_eq!(answers.len(), 1),
        other => panic!("unexpected choice: {other:?}"),
    }
}
