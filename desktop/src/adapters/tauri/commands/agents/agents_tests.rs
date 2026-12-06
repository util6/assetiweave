use super::*;

#[test]
fn test_agents_module_exports_expected_commands() {
    let _ = list_agent_catalog;
    let _ = check_agent_connection;
    let _ = list_agent_models;
    let _ = cancel_agent_model_probe;
    let _ = get_ai_execution_task;
    let _ = list_ai_execution_tasks;
    let _ = cancel_ai_execution_task;
    let _ = agent_session_get;
}
