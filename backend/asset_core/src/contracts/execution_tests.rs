use super::*;
use agent_contracts::{
    AgentExecutionMode, AgentExecutionPortError, AgentExecutionPurpose, AgentExecutionRequest,
    AgentExecutionTarget, ExecutionCancellation,
};

#[tokio::test]
async fn unconfigured_execution_port_reports_unavailable_and_empty_targets() {
    let port = unconfigured_execution_port();
    assert!(port.list_available_targets().is_empty());

    let target = AgentExecutionTarget::for_legacy_agent("opencode");
    let availability = port.check_availability_cached(&target);
    assert!(!availability.available);
    assert_eq!(
        availability.error_code.as_deref(),
        Some("execution_port_unconfigured")
    );

    let model_err = port
        .discover_models(&target)
        .await
        .expect_err("unconfigured port rejects model discovery");
    assert!(matches!(
        model_err,
        AgentExecutionPortError::AgentNotFound { .. }
    ));

    let exec_err = port
        .execute(AgentExecutionRequest {
            execution_id: "exec-unconfigured".to_string(),
            target,
            purpose: AgentExecutionPurpose::Translation,
            mode: AgentExecutionMode::OneShot,
            prompt: "hi".to_string(),
            structured_input: None,
            limits: Default::default(),
            recall_tools: None,
            extra_env: Default::default(),
            approval_hook: None,
            cancellation: ExecutionCancellation::new(),
            observer: None,
        })
        .await
        .expect_err("unconfigured port rejects execution");
    assert!(matches!(
        exec_err,
        AgentExecutionPortError::AgentNotFound { .. }
    ));
}
