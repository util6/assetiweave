//! Cross-crate agent error contract tests moved from `asset_core` error tests
//! during T14 (asset_core lost its `agent_engine` dependency).

use asset_core::contracts::AppError;

#[test]
fn agent_definition_error_explicitly_maps_to_validation() {
    let error = asset_service::agents::AgentId::parse("INVALID AGENT")
        .map_err(|error| AppError::Validation(error.to_string()))
        .expect_err("fixture id must be invalid");

    assert_eq!(error.code(), "validation_error");
    assert!(!error.retryable());
    assert!(error.to_string().contains("agent id"));
}
