use super::*;

#[test]
fn test_agents_module_exports_expected_commands() {
    let _ = list_agent_catalog;
    let _ = check_agent_connection;
    let _ = list_agent_models;
    let _ = cancel_agent_model_probe;
    let _ = agent_session_get;
    let _ = list_orchestration_runs;
    let _ = get_orchestration_run;
    let _ = cancel_orchestration_run;
    let _ = list_orchestration_gates;
    let _ = decide_orchestration_gate;
}
