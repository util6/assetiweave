//! Bounded single-shot / repair-once execution engine (ADR-0031 Decisions 2–3).
//!
//! Enforces strict hard-stop circuit breakers: NEVER triggers repair-once on quota limits,
//! auth failures, cancellations, timeouts, tool-call denials, or truncated output (`Length`).

use std::time::Instant;

use agent_contracts::{
    AgentExecutionLimits, AgentExecutionMode, AgentExecutionPortError, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AiBusinessSlot, ExecutionCancellation,
    InferenceInput, InferenceMessage, InferenceStopReason, ProviderError, ScopedEphemeralGuard,
};
use asset_core::contracts::agents::{resolve_binding, ResolvedAiBinding};
use asset_core::contracts::{AppError, AppResult};
use asset_core::runtime::app_settings::BackendSettings;
use asset_core::runtime::KernelRuntime;

use crate::engine::capability::{
    CapabilityExecContext, PreparedDispatch, SingleShotCapability, VerificationOutcome,
};
use crate::engine::contract::CapabilityContract;
use crate::types::OrchestrationExecutionMeta;

/// Returns `true` when `error` must NEVER trigger a repair-once retry.
pub fn is_repair_forbidden_error(error: &AgentExecutionPortError) -> bool {
    matches!(
        error,
        AgentExecutionPortError::Provider(
            ProviderError::UsageLimit { .. }
                | ProviderError::AuthRequired { .. }
                | ProviderError::Cancelled { .. }
                | ProviderError::Timeout { .. }
        ) | AgentExecutionPortError::Cancelled { .. }
            | AgentExecutionPortError::Timeout { .. }
    ) || error.code() == "tool_call_denied"
}

/// Returns `true` when a completed response must NEVER trigger a repair-once retry (e.g. truncation).
pub fn is_repair_forbidden_response(response: &AgentExecutionResponse) -> bool {
    response.stop_reason == Some(InferenceStopReason::Length)
}

/// Resolves `slot` strictly through `asset_core`'s binding gate with zero cross-instance fallback.
pub async fn resolve_slot_binding(
    kernel: &KernelRuntime,
    slot: AiBusinessSlot,
) -> AppResult<ResolvedAiBinding> {
    let settings = BackendSettings::from_value(&kernel.app_settings_value())?;
    let port = kernel.agent_execution_port();
    let candidates = port.list_binding_candidates().await;
    resolve_binding(&settings, slot, &candidates)
}

/// Resolves a capability's binding, honoring `capabilityOverrides[capability.id]` while
/// still validating the override instance against `default_slot`'s capability gate.
pub async fn resolve_capability_binding(
    kernel: &KernelRuntime,
    contract: &CapabilityContract,
) -> AppResult<ResolvedAiBinding> {
    let mut settings = BackendSettings::from_value(&kernel.app_settings_value())?;
    if let Some(override_binding) = settings
        .capability_overrides
        .get(contract.id.as_str())
        .cloned()
    {
        if !override_binding.provider_instance_id.trim().is_empty() {
            settings
                .ai_business_bindings
                .insert(contract.default_slot.as_str().to_string(), override_binding);
        }
    }
    let port = kernel.agent_execution_port();
    let candidates = port.list_binding_candidates().await;
    resolve_binding(&settings, contract.default_slot, &candidates)
}

/// Executes a full `SingleShotCapability` lifecycle: `prepare -> dispatch/repair -> verify -> commit`.
pub async fn execute_single_shot<C: SingleShotCapability>(
    ctx: &CapabilityExecContext,
    capability: &C,
    input: &C::Input,
) -> AppResult<(C::Output, OrchestrationExecutionMeta)> {
    let prepared = capability.prepare(ctx, input).await?;
    let (output, meta) = run_prepared_single_shot(
        ctx.kernel(),
        capability.contract(),
        prepared,
        ctx.cancellation(),
        |raw_text| capability.verify(input, raw_text),
        |diagnostics| capability.build_repair_prompt(diagnostics),
    )
    .await?;
    let committed = capability.commit(ctx, input, output, &meta).await?;
    Ok((committed, meta))
}

/// Executes a prepared dispatch with bounded in-session repair (shared between production and unit tests).
pub(crate) async fn run_prepared_single_shot<T, V, R>(
    kernel: &KernelRuntime,
    contract: &CapabilityContract,
    prepared: PreparedDispatch,
    cancellation: &ExecutionCancellation,
    mut verify: V,
    mut build_repair_prompt: R,
) -> AppResult<(T, OrchestrationExecutionMeta)>
where
    V: FnMut(&str) -> VerificationOutcome<T>,
    R: FnMut(&[String]) -> String,
{
    let started = Instant::now();
    let binding = resolve_capability_binding(kernel, contract).await?;
    let port = kernel.agent_execution_port();
    let scope_guard = (contract.max_repair_attempts > 0).then(|| {
        ScopedEphemeralGuard::new(
            port.clone(),
            format!("ai-orch-{}-{}", contract.id.as_str(), uuid::Uuid::new_v4()),
        )
    });

    let mut messages = vec![InferenceMessage::user_text(&prepared.user_prompt)];
    let mut current_prompt = prepared.user_prompt.clone();
    let mut repair_attempts: u8 = 0;

    let result = loop {
        let mode = scope_guard
            .as_ref()
            .map_or(AgentExecutionMode::OneShot, ScopedEphemeralGuard::mode);
        let request = AgentExecutionRequest {
            execution_id: format!("ai-orch-{}", uuid::Uuid::new_v4()),
            target: AgentExecutionTarget::for_instance(binding.instance_id.clone())
                .with_model(binding.model.clone()),
            purpose: contract.default_slot.purpose(),
            mode,
            prompt: current_prompt.clone(),
            structured_input: Some(InferenceInput {
                system_instruction: prepared.system_instruction.clone(),
                messages: messages.clone(),
                tools: Vec::new(),
                response_format: prepared.response_format.clone(),
                max_output_tokens: prepared.max_output_tokens,
                // Must stay `None` by default so reasoning models do not reject the request.
                temperature: None,
            }),
            limits: AgentExecutionLimits::default(),
            recall_tools: None,
            extra_env: prepared.extra_env.clone(),
            approval_hook: None,
            cancellation: cancellation.clone(),
            observer: None,
        };

        let response = match port.execute(request).await {
            Ok(response) => response,
            Err(error) => {
                // Transport, auth, quota, cancellation, timeout, and tool denial are never repaired.
                let _ = is_repair_forbidden_error(&error);
                break Err(AppError::Domain {
                    code: error.code().to_string(),
                    message: error.to_string(),
                    retryable: error.retryable(),
                    details: None,
                });
            }
        };

        if is_repair_forbidden_response(&response) {
            break Err(AppError::Domain {
                code: "output_truncated".to_string(),
                message: format!(
                    "capability '{}' output was truncated (stop_reason=length); refusing repair-once",
                    contract.id.as_str()
                ),
                retryable: false,
                details: None,
            });
        }

        match verify(&response.text) {
            VerificationOutcome::Valid(output) => {
                let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let meta = OrchestrationExecutionMeta {
                    instance_id: response
                        .resolved_instance_id
                        .unwrap_or_else(|| binding.instance_id.clone()),
                    requested_model: response.requested_model.or_else(|| binding.model.clone()),
                    structured_output_mode: response.structured_output_mode,
                    stop_reason: response.stop_reason,
                    repair_attempts,
                    usage: response.usage,
                    elapsed_ms,
                };
                break Ok((output, meta));
            }
            VerificationOutcome::NeedsRepair { diagnostics } => {
                if repair_attempts >= contract.max_repair_attempts {
                    break Err(AppError::Domain {
                        code: "capability_output_invalid".to_string(),
                        message: format!(
                            "capability '{}' failed deterministic verification after {} repair attempt(s): {}",
                            contract.id.as_str(),
                            repair_attempts,
                            diagnostics.join("; ")
                        ),
                        retryable: false,
                        details: Some(Box::new(serde_json::json!({
                            "capabilityId": contract.id.as_str(),
                            "repairAttempts": repair_attempts,
                            "diagnostics": diagnostics,
                        }))),
                    });
                }
                repair_attempts += 1;
                let repair_prompt = build_repair_prompt(&diagnostics);
                messages.push(InferenceMessage::assistant_text(&response.text));
                messages.push(InferenceMessage::user_text(&repair_prompt));
                current_prompt = repair_prompt;
            }
        }
    };

    if let Some(guard) = scope_guard {
        if let Err(cleanup_err) = guard.close().await {
            tracing::warn!(%cleanup_err, "scoped ephemeral teardown failed after capability run");
        }
    }

    result
}

#[cfg(test)]
#[path = "executor_tests.rs"]
mod tests;
