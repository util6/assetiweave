use super::workflow::parse_model_lines;
use super::*;
use crate::backend::application::agents::ResolvedAiBinding;
use crate::backend::infrastructure::agent_execution::AiExecutionError;
use agent_contracts::{
    AgentAvailabilitySnapshot, AgentExecutionPort, AgentExecutionPortError, AgentExecutionPurpose,
    AgentExecutionRequest, AgentExecutionResponse, AgentExecutionTarget, AiBusinessSlot,
    ModelDescriptor, ProviderInstanceId,
};
use async_trait::async_trait;
use std::sync::{Arc, Mutex};

#[test]
fn ai_model_selection_error_keeps_its_structured_code() {
    let error = app_error_from_ai(AiExecutionError::ModelSelectionFailed {
        detail: Some("fixture model is unavailable".to_string()),
    });
    let view = error.view();

    assert_eq!(view.code, "model_selection_failed");
    assert!(!view.retryable);
    assert!(view.message.contains("fixture model is unavailable"));
}

#[test]
fn ai_protocol_detail_keeps_retryability_and_detail() {
    let error = app_error_from_ai(AiExecutionError::ProtocolDetail {
        operation: "initialize",
        detail: "fixture handshake failed".to_string(),
    });
    let view = error.view();

    assert_eq!(view.code, "protocol_failed");
    assert!(view.retryable);
    assert!(view.message.contains("fixture handshake failed"));
}

struct FakeRuntime {
    requests: Mutex<Vec<AgentExecutionRequest>>,
    result_text: String,
}

impl FakeRuntime {
    fn new(result_text: &str) -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(Vec::new()),
            result_text: result_text.to_string(),
        })
    }
}

#[async_trait]
impl AgentExecutionPort for FakeRuntime {
    async fn execute(
        &self,
        request: AgentExecutionRequest,
    ) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
        self.requests.lock().unwrap().push(request.clone());
        Ok(AgentExecutionResponse {
            text: self.result_text.clone(),
            resolved_instance_id: request.target.provider_instance_id.clone(),
            resolved_agent_id: request
                .target
                .preferred_target_id()
                .unwrap_or("opencode")
                .to_string(),
            protocol: "acp".to_string(),
            requested_model: request.target.model,
            elapsed_ms: 1,
            replay_text: None,
            usage: None,
        })
    }

    fn check_availability_cached(
        &self,
        _target: &AgentExecutionTarget,
    ) -> AgentAvailabilitySnapshot {
        AgentAvailabilitySnapshot {
            target_id: "opencode".to_string(),
            available: true,
            installed: true,
            connected: true,
            version: Some("opencode-test 1.0".to_string()),
            error_code: None,
            error: None,
        }
    }

    fn discover_models_cached(
        &self,
        _target: &AgentExecutionTarget,
    ) -> Result<Vec<ModelDescriptor>, AgentExecutionPortError> {
        Ok(
            crate::backend::infrastructure::agent_execution::parse_model_descriptors_from_bytes(
                b"model/z\nmodel/a\nmodel/z\n",
            ),
        )
    }
}

fn bound(instance: &str, model: Option<&str>) -> ResolvedAiBinding {
    ResolvedAiBinding {
        slot: AiBusinessSlot::TranslationCard,
        instance_id: ProviderInstanceId::parse(instance).expect("valid instance slug"),
        model: model.map(str::to_string),
    }
}

fn bound_for(slot: AiBusinessSlot, instance: &str, model: Option<&str>) -> ResolvedAiBinding {
    ResolvedAiBinding {
        slot,
        instance_id: ProviderInstanceId::parse(instance).expect("valid instance slug"),
        model: model.map(str::to_string),
    }
}

#[tokio::test]
async fn translation_dispatches_to_the_bound_instance_by_instance_id() {
    let runtime = FakeRuntime::new("译文");

    let result = translate_conversation_card(
        runtime.clone(),
        bound("opencode", Some("model/a")),
        ConversationTranslationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "  translate this  ".to_string(),
        },
    )
    .await
    .unwrap();

    assert_eq!(result.translated_text, "译文");
    let requests = runtime.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    // Instance addressing only — `legacy_agent_id` must stay unset so the bridge has no
    // driver-level fallback to reach for.
    assert_eq!(
        requests[0]
            .target
            .provider_instance_id
            .as_ref()
            .map(|id| id.as_str()),
        Some("opencode")
    );
    assert_eq!(requests[0].target.legacy_agent_id, None);
    assert_eq!(requests[0].purpose, AgentExecutionPurpose::Translation);
    assert_eq!(requests[0].target.model.as_deref(), Some("model/a"));
    assert_eq!(requests[0].prompt, "translate this");
}

#[tokio::test]
async fn an_unpinned_model_follows_the_instance_default() {
    let runtime = FakeRuntime::new("译文");

    translate_conversation_card(
        runtime.clone(),
        bound("codex", None),
        ConversationTranslationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "translate".to_string(),
        },
    )
    .await
    .unwrap();

    let requests = runtime.requests.lock().unwrap();
    assert_eq!(requests[0].target.model, None);
}

#[tokio::test]
async fn prompt_optimization_uses_its_own_slot_binding() {
    let runtime = FakeRuntime::new("优化后的提示词");

    let result = optimize_prompt(
        runtime.clone(),
        bound_for(
            AiBusinessSlot::PromptOptimization,
            "codex",
            Some("reasoning"),
        ),
        PromptOptimizationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "optimize this prompt".to_string(),
        },
    )
    .await
    .unwrap();

    assert_eq!(result.optimized_text, "优化后的提示词");
    let requests = runtime.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].purpose,
        AgentExecutionPurpose::PromptOptimization
    );
    // The optimization slot binds its own instance — it no longer borrows translation's.
    assert_eq!(
        requests[0]
            .target
            .provider_instance_id
            .as_ref()
            .map(|id| id.as_str()),
        Some("codex")
    );
    assert_eq!(requests[0].target.model.as_deref(), Some("reasoning"));
}

#[tokio::test]
async fn translation_and_optimization_can_bind_different_instances() {
    let runtime = FakeRuntime::new("ok");

    translate_conversation_card(
        runtime.clone(),
        bound("opencode", Some("fast")),
        ConversationTranslationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "translate".to_string(),
        },
    )
    .await
    .unwrap();
    optimize_prompt(
        runtime.clone(),
        bound_for(AiBusinessSlot::PromptOptimization, "codex", Some("deep")),
        PromptOptimizationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "optimize".to_string(),
        },
    )
    .await
    .unwrap();

    let requests = runtime.requests.lock().unwrap();
    assert_eq!(
        requests[0]
            .target
            .provider_instance_id
            .as_ref()
            .map(|id| id.as_str()),
        Some("opencode")
    );
    assert_eq!(
        requests[1]
            .target
            .provider_instance_id
            .as_ref()
            .map(|id| id.as_str()),
        Some("codex")
    );
}

#[tokio::test]
async fn an_oversized_prompt_fails_before_the_port_is_touched() {
    let runtime = FakeRuntime::new("unused");

    let oversized = translate_conversation_card(
        runtime.clone(),
        bound("opencode", None),
        ConversationTranslationRequest {
            provider: ConversationTranslationProvider::Cli,
            prompt: "x".repeat(200_001),
        },
    )
    .await;

    assert!(matches!(
        oversized.unwrap_err(),
        AppError::Validation(message) if message == "translation prompt is too large"
    ));
    assert!(runtime.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn reserved_providers_keep_existing_errors_without_execution() {
    let runtime = FakeRuntime::new("unused");

    let google = translate_conversation_card(
        runtime.clone(),
        bound("opencode", None),
        ConversationTranslationRequest {
            provider: ConversationTranslationProvider::Google,
            prompt: "translate".to_string(),
        },
    )
    .await
    .unwrap_err();
    let apple = translate_conversation_card(
        runtime.clone(),
        bound("opencode", None),
        ConversationTranslationRequest {
            provider: ConversationTranslationProvider::Apple,
            prompt: "translate".to_string(),
        },
    )
    .await
    .unwrap_err();

    assert!(matches!(google, AppError::Validation(_)));
    assert!(matches!(apple, AppError::Validation(_)));
    assert!(runtime.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn prompt_optimization_still_requires_the_cli_channel() {
    let runtime = FakeRuntime::new("unused");

    let error = optimize_prompt(
        runtime.clone(),
        bound_for(AiBusinessSlot::PromptOptimization, "codex", None),
        PromptOptimizationRequest {
            provider: ConversationTranslationProvider::Google,
            prompt: "optimize".to_string(),
        },
    )
    .await
    .unwrap_err();

    assert!(matches!(error, AppError::Validation(_)));
    assert!(runtime.requests.lock().unwrap().is_empty());
}

#[test]
fn a_healthy_binding_reports_its_own_instance_as_available() {
    let availability = binding_availability(Some(&bound("opencode", None)), None);
    assert!(availability.available);
    assert_eq!(availability.agent_id.as_deref(), Some("opencode"));
    assert_eq!(availability.error, None);
}

#[test]
fn a_binding_needing_repair_is_never_reported_as_available() {
    let availability =
        binding_availability(None, Some("ai_binding_needs_repair: gone".to_string()));
    assert!(!availability.available);
    assert_eq!(availability.agent_id, None);
    assert!(availability
        .error
        .as_deref()
        .is_some_and(|error| error.contains("ai_binding_needs_repair")));
}

#[test]
fn bound_models_come_from_the_bound_instance_only() {
    let candidates = vec![agent_contracts::AgentBindingCandidate {
        target_id: "opencode".to_string(),
        provider_instance_id: ProviderInstanceId::parse("opencode").ok(),
        display_name: "OpenCode".to_string(),
        driver: agent_contracts::DriverKind::OpenCode,
        account_identifier: None,
        storage_layout: agent_contracts::StorageLayout::AuthOverlay,
        plan_label: None,
        is_default_for_driver: false,
        quota_summary: None,
        enabled: true,
        available: true,
        connected: true,
        connectivity_status: agent_contracts::ConnectivityStatus::Connected,
        error_code: None,
        error_message: None,
        models_retained: false,
        cooldown_until: None,
        capabilities: agent_contracts::ProviderCapabilities {
            probe_state: agent_contracts::CapabilityProbeState::Confirmed,
            ..agent_contracts::ProviderCapabilities::default()
        },
        models: vec![ModelDescriptor::simple("model/a", "A")],
        default_model: None,
    }];

    let ok = list_bound_models(Some(&bound("opencode", None)), &candidates, None);
    assert_eq!(ok.models, ["model/a"]);
    assert_eq!(ok.error, None);

    // A binding pointing at a different instance must not borrow this instance's models.
    let wrong = list_bound_models(Some(&bound("codex", None)), &candidates, None);
    assert!(wrong.models.is_empty());
    assert!(wrong
        .error
        .as_deref()
        .is_some_and(|error| error.contains("ai_binding_needs_repair")));

    let unbound = list_bound_models(None, &candidates, None);
    assert!(unbound.models.is_empty());
    assert_eq!(unbound.error.as_deref(), Some("ai_binding_needs_repair"));
}

#[test]
fn model_line_parsing_stays_stable_and_capped() {
    let over_limit = (0..501)
        .rev()
        .map(|index| format!("model/{index:03}\n"))
        .collect::<String>();
    let parsed = parse_model_lines(over_limit.as_bytes());
    assert_eq!(parsed.len(), 500);
    assert_eq!(parsed.first().map(String::as_str), Some("model/000"));
    assert_eq!(parsed.last().map(String::as_str), Some("model/499"));
}
