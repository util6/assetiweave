use super::*;
use crate::error::ProviderError;
use chrono::Utc;
use futures_executor::block_on;

#[test]
fn agent_contracts_manifest_has_zero_heavy_or_io_dependencies() {
    let manifest = include_str!("../Cargo.toml");
    for forbidden in ["tokio", "sqlx", "rusqlite", "axum", "tauri", "reqwest"] {
        assert!(
            !manifest.contains(forbidden),
            "agent_contracts Cargo.toml must not depend on {forbidden}"
        );
    }
}

#[test]
fn execution_cancellation_wakes_awaiters() {
    let token = ExecutionCancellation::new();
    assert!(!token.is_cancelled());

    let cloned = token.clone();
    cloned.cancel();
    assert!(token.is_cancelled());

    block_on(async {
        token.cancelled().await;
    });
}

#[test]
fn execution_request_validation_enforces_recall_and_prompt_invariants() {
    let base = AgentExecutionRequest {
        execution_id: "exec-1".to_string(),
        target: AgentExecutionTarget::for_legacy_agent("opencode"),
        purpose: AgentExecutionPurpose::Translation,
        mode: AgentExecutionMode::OneShot,
        prompt: "Translate this".to_string(),
        structured_input: None,
        limits: AgentExecutionLimits::default(),
        recall_tools: None,
        extra_env: BTreeMap::new(),
        approval_hook: None,
        cancellation: ExecutionCancellation::new(),
        observer: None,
    };
    assert!(base.validate().is_ok());

    let mut env_secret = base.clone();
    env_secret
        .extra_env
        .insert("AIWC_POLICY_TOKEN".to_string(), "tok-super-secret".to_string());
    assert!(env_secret.validate().is_ok());
    let debug = format!("{env_secret:?}");
    assert!(!debug.contains("tok-super-secret"));
    assert!(debug.contains("AIWC_POLICY_TOKEN"));

    let mut bad_env = base.clone();
    bad_env
        .extra_env
        .insert("BAD KEY".to_string(), "x".to_string());
    assert!(matches!(
        bad_env.validate(),
        Err(AgentExecutionPortError::InvalidRequest { .. })
    ));

    let mut empty_scope = base.clone();
    empty_scope.mode = AgentExecutionMode::ScopedEphemeral {
        scope_key: "   ".to_string(),
    };
    assert!(matches!(
        empty_scope.validate(),
        Err(AgentExecutionPortError::InvalidRequest { .. })
    ));

    let recall_missing_tools = AgentExecutionRequest {
        purpose: AgentExecutionPurpose::Recall,
        mode: AgentExecutionMode::Persistent {
            context_key: "memory-recall:1".to_string(),
            replay: false,
            restore_only: false,
        },
        ..base.clone()
    };
    assert!(matches!(
        recall_missing_tools.validate(),
        Err(AgentExecutionPortError::RecallToolsUnavailable { .. })
    ));

    let empty_prompt = AgentExecutionRequest {
        prompt: "   ".to_string(),
        ..base.clone()
    };
    assert!(matches!(
        empty_prompt.validate(),
        Err(AgentExecutionPortError::InvalidRequest { .. })
    ));

    let structured_only = AgentExecutionRequest {
        prompt: "   ".to_string(),
        structured_input: Some(InferenceInput::user_text("Structured hello")),
        ..base
    };
    assert!(structured_only.validate().is_ok());
}

#[test]
fn unsupported_capability_error_carries_the_missing_capability_list() {
    let err = AgentExecutionPortError::UnsupportedCapability {
        purpose: "translation".to_string(),
        missing: vec!["ephemeral_session".to_string()],
        unconfirmed: false,
    };
    assert_eq!(err.code(), "unsupported_capability");
    assert!(!err.retryable());
    let view = err.to_view();
    assert_eq!(view.code, "unsupported_capability");
    assert!(view.message.contains("ephemeral_session"));

    // The unconfirmed case must stay distinguishable: nothing was denied, the snapshot was
    // simply never observed, so the message must say so instead of listing phantom gaps.
    let unconfirmed = AgentExecutionPortError::UnsupportedCapability {
        purpose: "translation".to_string(),
        missing: Vec::new(),
        unconfirmed: true,
    };
    assert!(unconfirmed.to_view().message.contains("not yet confirmed"));
}

#[test]
fn port_error_preserves_usage_limit_semantics() {
    let reset = Utc::now();
    let err = AgentExecutionPortError::Provider(ProviderError::usage_limit(
        Some(reset),
        "Rate limit hit",
    ));
    assert_eq!(err.code(), "usage_limit");
    assert!(err.retryable());
    let view = err.to_view();
    assert_eq!(view.code, "usage_limit");
    assert!(view.retryable);
}
