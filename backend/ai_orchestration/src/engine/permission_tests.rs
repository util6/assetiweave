use super::*;
use agent_contracts::{RuntimeRequestId, RuntimeRequestKind, ThreadId};

#[tokio::test]
async fn default_policy_and_deny_all_approval_handler_behave_explicitly() {
    let cap = CapabilityId::parse("translation.card").expect("valid cap");
    let policy = DefaultFollowAccountPolicy;
    assert_eq!(
        policy.evaluate(&cap, "aiwc conversation outline"),
        PermissionVerdict::AutoAllow
    );
    assert_eq!(policy.evaluate(&cap, "   "), PermissionVerdict::AutoDeny);

    let handler = DenyAllApprovalHandler;
    let event = ProviderEvent::ApprovalRequested {
        thread_id: ThreadId::parse("t-1").expect("thread"),
        turn_id: None,
        request_id: RuntimeRequestId::parse("req-1").expect("req"),
        kind: RuntimeRequestKind::Command,
        prompt: "ls".to_string(),
        reason: None,
        tool_name: Some("Bash".to_string()),
        command: Some("ls".to_string()),
        raw_input: None,
        options: Vec::new(),
    };
    assert_eq!(
        handler.handle_approval(&event).await,
        Some(ApprovalDecision::Decline)
    );
}
