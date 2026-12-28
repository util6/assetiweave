use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use agent_contracts::{
    AgentBindingCandidate, AgentExecutionCleanup, AgentExecutionMode, AgentExecutionPort,
    AgentExecutionPortError, AgentExecutionRequest, AgentExecutionResponse, AgentExecutionTarget,
    AiBusinessSlot, CapabilityProbeState, DriverKind, ExecutionCancellation, InferenceStopReason,
    ModelDescriptor, ProviderCapabilities, ProviderError, ProviderInstanceId, StorageLayout,
    StructuredOutputMode,
};
use asset_core::db::Database;
use asset_core::runtime::app_settings::canonicalize_settings;
use asset_core::runtime::{KernelRuntime, RuntimeConfig};
use asset_core::tasks::TaskRuntime;
use async_trait::async_trait;

use super::*;
use crate::engine::contract::{CapabilityContract, OutputContract};
use crate::types::{CapabilityId, ExecutionShape, AI_BINDING_NEEDS_REPAIR_CODE};

struct ScriptedPort {
    candidates: Vec<AgentBindingCandidate>,
    outcomes: Mutex<VecDeque<Result<AgentExecutionResponse, AgentExecutionPortError>>>,
    seen_requests: Mutex<Vec<AgentExecutionRequest>>,
    close_calls: AtomicUsize,
}

impl ScriptedPort {
    fn new(
        candidates: Vec<AgentBindingCandidate>,
        outcomes: Vec<Result<AgentExecutionResponse, AgentExecutionPortError>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            candidates,
            outcomes: Mutex::new(outcomes.into()),
            seen_requests: Mutex::new(Vec::new()),
            close_calls: AtomicUsize::new(0),
        })
    }

    fn call_count(&self) -> usize {
        self.seen_requests.lock().expect("lock").len()
    }

    fn close_count(&self) -> usize {
        self.close_calls.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<AgentExecutionRequest> {
        self.seen_requests.lock().expect("lock").clone()
    }
}

#[async_trait]
impl AgentExecutionPort for ScriptedPort {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        self.seen_requests.lock().expect("lock").push(request);
        self.outcomes
            .lock()
            .expect("lock")
            .pop_front()
            .expect("unexpected extra execute call")
    }

    async fn list_binding_candidates(&self) -> Vec<AgentBindingCandidate> {
        self.candidates.clone()
    }

    async fn close_scoped_ephemeral(
        &self,
        _scope_key: &str,
    ) -> Result<Option<AgentExecutionCleanup>, AgentExecutionPortError> {
        self.close_calls.fetch_add(1, Ordering::SeqCst);
        Ok(None)
    }
}

fn ready_candidate(id: &str) -> AgentBindingCandidate {
    AgentBindingCandidate {
        target_id: id.to_string(),
        provider_instance_id: Some(ProviderInstanceId::parse(id).expect("id")),
        display_name: id.to_string(),
        driver: DriverKind::DirectHttp,
        account_identifier: None,
        storage_layout: StorageLayout::AuthOverlay,
        plan_label: None,
        is_default_for_driver: true,
        quota_summary: None,
        enabled: true,
        available: true,
        connected: true,
        connectivity_status: agent_contracts::ConnectivityStatus::Connected,
        error_code: None,
        error_message: None,
        models_retained: false,
        cooldown_until: None,
        capabilities: ProviderCapabilities {
            supports_text_generation: true,
            supports_ephemeral_session: true,
            supports_stateless_inference: true,
            supports_native_system_instruction: true,
            probe_state: CapabilityProbeState::Confirmed,
            ..ProviderCapabilities::default()
        },
        models: vec![ModelDescriptor::simple("m1", "M1")],
        default_model: Some("m1".to_string()),
    }
}

fn ok_response(text: &str, stop_reason: InferenceStopReason) -> AgentExecutionResponse {
    AgentExecutionResponse {
        text: text.to_string(),
        resolved_instance_id: Some(ProviderInstanceId::parse("inst-a").expect("id")),
        resolved_agent_id: "inst-a".to_string(),
        protocol: "direct_http".to_string(),
        requested_model: Some("m1".to_string()),
        elapsed_ms: 5,
        replay_text: None,
        usage: None,
        stop_reason: Some(stop_reason),
        structured_output_mode: Some(StructuredOutputMode::PromptJsonFallback),
    }
}

fn contract(max_repair_attempts: u8) -> CapabilityContract {
    CapabilityContract {
        id: CapabilityId::parse("prompt.optimization").expect("id"),
        display_name: "Prompt".to_string(),
        description: "Test".to_string(),
        default_slot: AiBusinessSlot::PromptOptimization,
        shape: ExecutionShape::SingleShotTransform,
        tools: Vec::new(),
        guidance_version: "v1".to_string(),
        output_contract: OutputContract::json_schema(
            "prompt_out",
            serde_json::json!({ "type": "object" }),
        ),
        max_repair_attempts,
        requires_run_ledger: false,
    }
}

async fn test_kernel(
    port: Arc<dyn AgentExecutionPort>,
    bound_instance: Option<&str>,
) -> (tempfile::TempDir, Arc<KernelRuntime>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("app.db");
    let db =
        asset_core::db::open_migrated_database(&db_path, asset_core::db::DatabasePoolProfile::Cli)
            .await
            .expect("open db");
    let raw_settings = match bound_instance {
        Some(instance_id) => serde_json::json!({
            "aiBusinessBindings": {
                "prompt.optimization": {
                    "providerInstanceId": instance_id,
                    "modelId": "m1"
                }
            }
        }),
        None => serde_json::json!({}),
    };
    let settings = canonicalize_settings(raw_settings).expect("settings");
    let kernel = KernelRuntime::new(
        db_path.clone(),
        Database::from_pool(db.pool().clone()),
        port,
        TaskRuntime::new(),
        Arc::new(RuntimeConfig::for_isolated_db(db_path)),
        settings,
    );
    (dir, kernel)
}

#[tokio::test]
async fn repair_once_reuses_scoped_ephemeral_session_and_closes_on_success_and_exhaustion() {
    // 1. Succeeds on repair attempt 2 using the same scope_key and closes once.
    let port = ScriptedPort::new(
        vec![ready_candidate("inst-a")],
        vec![
            Ok(ok_response("not-json", InferenceStopReason::Stop)),
            Ok(ok_response("OK:fixed", InferenceStopReason::Stop)),
        ],
    );
    let (_dir, kernel) = test_kernel(port.clone(), Some("inst-a")).await;
    let (out, meta) = run_prepared_single_shot(
        kernel.as_ref(),
        &contract(1),
        PreparedDispatch::plain(Some("system".to_string()), "initial"),
        &ExecutionCancellation::new(),
        |raw| {
            if raw.starts_with("OK:") {
                VerificationOutcome::Valid(raw.to_string())
            } else {
                VerificationOutcome::NeedsRepair {
                    diagnostics: vec!["must start with OK:".to_string()],
                }
            }
        },
        |diag| format!("fix: {}", diag.join(",")),
    )
    .await
    .expect("repair succeeds");
    assert_eq!(out, "OK:fixed");
    assert_eq!(meta.repair_attempts, 1);
    assert_eq!(port.call_count(), 2);
    assert_eq!(port.close_count(), 1);
    let reqs = port.requests();
    assert_eq!(reqs[0].mode, reqs[1].mode);
    assert!(matches!(
        reqs[0].mode,
        AgentExecutionMode::ScopedEphemeral { .. }
    ));
    assert_eq!(
        reqs[0]
            .structured_input
            .as_ref()
            .and_then(|i| i.temperature),
        None
    );

    // 2. Exhausts repair attempts and fails honestly without fabricating output.
    let port2 = ScriptedPort::new(
        vec![ready_candidate("inst-a")],
        vec![
            Ok(ok_response("bad-1", InferenceStopReason::Stop)),
            Ok(ok_response("bad-2", InferenceStopReason::Stop)),
        ],
    );
    let (_dir2, kernel2) = test_kernel(port2.clone(), Some("inst-a")).await;
    let err = run_prepared_single_shot(
        kernel2.as_ref(),
        &contract(1),
        PreparedDispatch::plain(None, "initial"),
        &ExecutionCancellation::new(),
        |_| VerificationOutcome::<String>::NeedsRepair {
            diagnostics: vec!["bad format".to_string()],
        },
        |_| "retry".to_string(),
    )
    .await
    .expect_err("must fail honestly");
    assert_eq!(err.code(), "capability_output_invalid");
    assert_eq!(port2.call_count(), 2);
    assert_eq!(port2.close_count(), 1);
}

#[tokio::test]
async fn all_six_hard_stop_classes_never_trigger_repair_once() {
    let errors = vec![
        AgentExecutionPortError::Provider(ProviderError::usage_limit(None, "429")),
        AgentExecutionPortError::Provider(ProviderError::AuthRequired {
            message: "signed out".to_string(),
            requires_sign_in: true,
        }),
        AgentExecutionPortError::Cancelled {
            message: "cancelled".to_string(),
        },
        AgentExecutionPortError::Timeout {
            message: "timed out".to_string(),
        },
        AgentExecutionPortError::ExecutionFailed {
            code: "tool_call_denied".to_string(),
            message: "denied".to_string(),
            retryable: false,
        },
    ];

    for err in errors {
        assert!(is_repair_forbidden_error(&err));
        let port = ScriptedPort::new(vec![ready_candidate("inst-a")], vec![Err(err)]);
        let (_dir, kernel) = test_kernel(port.clone(), Some("inst-a")).await;
        let outcome = run_prepared_single_shot(
            kernel.as_ref(),
            &contract(2),
            PreparedDispatch::plain(None, "go"),
            &ExecutionCancellation::new(),
            |_| VerificationOutcome::<String>::NeedsRepair {
                diagnostics: vec!["must not run".to_string()],
            },
            |_| "must not run".to_string(),
        )
        .await;
        assert!(outcome.is_err());
        assert_eq!(port.call_count(), 1, "must never repair on hard-stop error");
        assert_eq!(port.close_count(), 1);
    }

    // 6th hard-stop: truncated output (`InferenceStopReason::Length`)
    let port = ScriptedPort::new(
        vec![ready_candidate("inst-a")],
        vec![Ok(ok_response("{\"trunc", InferenceStopReason::Length))],
    );
    let (_dir, kernel) = test_kernel(port.clone(), Some("inst-a")).await;
    let err = run_prepared_single_shot(
        kernel.as_ref(),
        &contract(2),
        PreparedDispatch::plain(None, "go"),
        &ExecutionCancellation::new(),
        |_| VerificationOutcome::<String>::NeedsRepair {
            diagnostics: vec!["must not run".to_string()],
        },
        |_| "must not run".to_string(),
    )
    .await
    .expect_err("truncated response must fail without repair");
    assert_eq!(err.code(), "output_truncated");
    assert_eq!(port.call_count(), 1);
    assert_eq!(port.close_count(), 1);
}

#[tokio::test]
async fn invalid_binding_returns_ai_binding_needs_repair_without_fallback() {
    let port = ScriptedPort::new(vec![ready_candidate("other-instance")], vec![]);
    let (_dir, kernel) = test_kernel(port.clone(), None).await;
    let err = run_prepared_single_shot(
        kernel.as_ref(),
        &contract(1),
        PreparedDispatch::plain(None, "go"),
        &ExecutionCancellation::new(),
        |raw| VerificationOutcome::Valid(raw.to_string()),
        |_| "retry".to_string(),
    )
    .await
    .expect_err("unbound slot must fail");
    assert_eq!(err.code(), AI_BINDING_NEEDS_REPAIR_CODE);
    assert_eq!(port.call_count(), 0);
    assert_eq!(
        AgentExecutionTarget::for_instance(ProviderInstanceId::parse("inst-a").expect("id"))
            .preferred_target_id(),
        Some("inst-a")
    );
}

#[tokio::test]
async fn capability_override_wins_while_enforcing_default_slot_gate() {
    let port = ScriptedPort::new(
        vec![
            ready_candidate("slot-inst"),
            ready_candidate("override-inst"),
        ],
        vec![Ok(ok_response("ok", InferenceStopReason::Stop))],
    );
    let (_dir, kernel) = test_kernel(port.clone(), Some("slot-inst")).await;
    kernel.update_app_settings_value(
        canonicalize_settings(serde_json::json!({
            "aiBusinessBindings": {
                "prompt.optimization": { "providerInstanceId": "slot-inst", "modelId": "m1" }
            },
            "capabilityOverrides": {
                "prompt.optimization": { "providerInstanceId": "override-inst", "modelId": "m1" }
            }
        }))
        .expect("settings"),
    );

    let binding = resolve_capability_binding(kernel.as_ref(), &contract(1))
        .await
        .expect("override resolves");
    assert_eq!(binding.instance_id.as_str(), "override-inst");

    // Override pointing at a missing instance fails with `ai_binding_needs_repair` (no fallback).
    kernel.update_app_settings_value(
        canonicalize_settings(serde_json::json!({
            "aiBusinessBindings": {
                "prompt.optimization": { "providerInstanceId": "slot-inst", "modelId": "m1" }
            },
            "capabilityOverrides": {
                "prompt.optimization": { "providerInstanceId": "missing-inst", "modelId": "m1" }
            }
        }))
        .expect("settings"),
    );
    let err = resolve_capability_binding(kernel.as_ref(), &contract(1))
        .await
        .expect_err("broken override must not fall back");
    assert_eq!(err.code(), AI_BINDING_NEEDS_REPAIR_CODE);
}
