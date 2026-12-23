#![allow(clippy::disallowed_methods)]
//! Cross-crate agent error contract tests moved from `asset_core` error tests
//! during T14 (asset_core lost its `agent_engine` dependency).

use asset_core::contracts::AppError;

#[test]
fn agent_definition_error_explicitly_maps_to_validation() {
    let error = agent_engine::domain::AgentId::parse("INVALID AGENT")
        .map_err(|error| AppError::Validation(error.to_string()))
        .expect_err("fixture id must be invalid");

    assert_eq!(error.code(), "validation_error");
    assert!(!error.retryable());
    assert!(error.to_string().contains("agent id"));
}

#[test]
fn ai_execution_error_uses_derive_instead_of_manual_error_impl() {
    let source = include_str!("../../../agent_engine/src/infrastructure/error.rs");
    assert!(!source.contains(concat!("impl fmt::Display for ", "AiExecutionError")));
    assert!(source.contains("thiserror::Error"));
}
