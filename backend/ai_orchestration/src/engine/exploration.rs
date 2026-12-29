//! Dual-channel bounded exploration engine (ADR-0031 T08).
//!
//! Channel selection is negotiated strictly from declarative [`ProviderCapabilities`]
//! and `aiwc` binary availability — ZERO `DriverKind` checks anywhere.
//! - Channel A (`ControlledAcpSandbox`): injects sealed `AIWC_POLICY_TOKEN` + `AIWC_BIN` + `PATH`
//!   in memory-only `extra_env` and enforces a strict fail-closed `AgentExecutionApprovalHook`.
//! - Channel B (`InProcessProxyFallback`): routes structured `call_cli` turns directly through
//!   the zero-Shell `in_process_router`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use agent_contracts::{
    AgentExecutionApprovalHook, AgentExecutionLimits, AgentExecutionMode, AgentExecutionRequest,
    AgentExecutionResponse, AgentExecutionTarget, AiBusinessSlot, ApprovalDecision,
    ApprovalHookAction, InferenceInput, InferenceMessage, ProviderCapabilities, ProviderEvent,
    RuntimeRequestKind, ScopedEphemeralGuard,
};
use asset_core::contracts::{
    build_path_with_binary_dir, is_command_allowed_at, normalize_cli_argv_for_policy,
    parse_and_validate_aiwc_shell_command_with_bin, AppError, AppResult, CliCommandRule,
    CliPolicyScope, AIWC_BIN_ENV, AIWC_POLICY_TOKEN_ENV,
};
use asset_core::host::load_or_create_cli_policy_key;
use async_trait::async_trait;

use crate::cli_policy::{
    execute_in_process_cli, CliPolicyRegistry, IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES,
};
use crate::engine::capability::{CapabilityExecContext, VerificationOutcome};
use crate::engine::contract::CapabilityContract;
use crate::engine::executor::{is_repair_forbidden_response, resolve_capability_binding};
use crate::engine::exploration_bin::{
    resolve_compatible_aiwc_bin, AiwcBinaryProbe, AiwcBinaryResolution, HostAiwcBinaryProbe,
};
use crate::engine::json_extract::parse_json_payload;
use crate::engine::permission::{DefaultFollowAccountPolicy, PermissionPolicy, PermissionVerdict};
use crate::types::{CapabilityId, OrchestrationExecutionMeta};

const DEFAULT_MAX_STEPS: usize = 12;
const DEFAULT_TOKEN_TTL_SECS: i64 = 600;
const DEFAULT_MAX_SOFT_DENIALS: usize = 3;
const MAX_BATCH_CLI_COMMANDS: usize = 6;
const SOFT_DECLINE_FEEDBACK: &str = "仅允许执行受控只读 aiwc 命令（conversation list/outline/card/search、memory state/recent/project），请改用 $AIWC_BIN ... --format json 继续。";

/// Selected execution channel for a bounded exploratory capability run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplorationChannel {
    /// Channel A: subprocess-backed ACP session with sealed `AIWC_POLICY_TOKEN` and approval hook.
    ControlledAcpSandbox,
    /// Channel B: zero-Shell multi-turn `call_cli` proxy inside this process.
    InProcessProxyFallback,
}

/// Pure capability-based channel negotiation (ZERO `DriverKind` inspection).
pub fn select_exploration_channel(
    capabilities: &ProviderCapabilities,
    aiwc_bin: Option<&Path>,
) -> ExplorationChannel {
    if capabilities.supports_ephemeral_session
        && capabilities.supports_tool_approval
        && aiwc_bin.is_some()
    {
        ExplorationChannel::ControlledAcpSandbox
    } else {
        ExplorationChannel::InProcessProxyFallback
    }
}

/// Parameters controlling one bounded dual-channel exploration run.
#[derive(Clone, Debug)]
pub struct ExplorationSpec {
    pub capability_id: CapabilityId,
    pub slot: AiBusinessSlot,
    pub system_instruction: Option<String>,
    pub initial_prompt: String,
    pub allowed_commands: Vec<CliCommandRule>,
    pub max_output_bytes: usize,
    pub max_steps: usize,
    pub max_repair_attempts: u8,
    pub token_ttl_secs: i64,
    pub aiwc_bin_override: Option<PathBuf>,
    pub binary_probe_override: Option<Arc<dyn AiwcBinaryProbe>>,
}

impl ExplorationSpec {
    pub fn new(
        capability_id: CapabilityId,
        slot: AiBusinessSlot,
        system_instruction: Option<String>,
        initial_prompt: impl Into<String>,
        allowed_commands: Vec<CliCommandRule>,
        max_output_bytes: usize,
    ) -> Self {
        Self {
            capability_id,
            slot,
            system_instruction,
            initial_prompt: initial_prompt.into(),
            allowed_commands,
            max_output_bytes,
            max_steps: DEFAULT_MAX_STEPS,
            max_repair_attempts: 1,
            token_ttl_secs: DEFAULT_TOKEN_TTL_SECS,
            aiwc_bin_override: None,
            binary_probe_override: None,
        }
    }
}

/// Result returned after exploration + deterministic verification succeed.
#[derive(Clone, Debug)]
pub struct ExplorationResult<T> {
    pub output: T,
    pub channel: ExplorationChannel,
    pub channel_fallback_reason: Option<String>,
    pub meta: OrchestrationExecutionMeta,
    pub steps_taken: usize,
}

/// Strict fail-closed approval hook for Channel A controlled `aiwc` invocations.
pub struct PolicyCliApprovalHook {
    capability_id: CapabilityId,
    token: String,
    aiwc_bin: Option<PathBuf>,
    registry: Arc<CliPolicyRegistry>,
    permission_policy: Arc<dyn PermissionPolicy>,
    denial_count: AtomicUsize,
    max_soft_denials: usize,
}

impl PolicyCliApprovalHook {
    pub fn new(
        capability_id: CapabilityId,
        token: String,
        registry: Arc<CliPolicyRegistry>,
        permission_policy: Arc<dyn PermissionPolicy>,
    ) -> Self {
        Self {
            capability_id,
            token,
            aiwc_bin: None,
            registry,
            permission_policy,
            denial_count: AtomicUsize::new(0),
            max_soft_denials: DEFAULT_MAX_SOFT_DENIALS,
        }
    }

    pub fn with_aiwc_bin(mut self, aiwc_bin: PathBuf) -> Self {
        self.aiwc_bin = Some(aiwc_bin);
        self
    }

    pub fn with_max_soft_denials(mut self, max_soft_denials: usize) -> Self {
        self.max_soft_denials = max_soft_denials;
        self
    }
}

fn extract_requested_command(
    command: Option<&str>,
    raw_input: Option<&serde_json::Value>,
) -> Option<String> {
    if let Some(cmd) = command.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(cmd.to_string());
    }
    raw_input
        .and_then(|v| v.get("command").or_else(|| v.get("cmd")))
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[async_trait]
impl AgentExecutionApprovalHook for PolicyCliApprovalHook {
    async fn decide_approval(&self, event: &ProviderEvent) -> Option<ApprovalDecision> {
        let ProviderEvent::ApprovalRequested {
            kind,
            command,
            raw_input,
            ..
        } = event
        else {
            return None;
        };
        if !matches!(kind, RuntimeRequestKind::Command) {
            return Some(ApprovalDecision::Decline);
        }
        let Some(raw_cmd) = extract_requested_command(command.as_deref(), raw_input.as_ref())
        else {
            return Some(ApprovalDecision::Decline);
        };
        let Ok(argv) =
            parse_and_validate_aiwc_shell_command_with_bin(&raw_cmd, self.aiwc_bin.as_deref())
        else {
            return Some(ApprovalDecision::Decline);
        };
        if !self.registry.verify(&self.token, &argv) {
            return Some(ApprovalDecision::Decline);
        }
        let action = argv.join(" ");
        match self
            .permission_policy
            .evaluate(&self.capability_id, &action)
        {
            PermissionVerdict::AutoAllow => Some(ApprovalDecision::Accept),
            PermissionVerdict::AskUser | PermissionVerdict::AutoDeny => {
                Some(ApprovalDecision::Decline)
            }
        }
    }

    async fn handle_approval(&self, event: &ProviderEvent) -> Option<ApprovalHookAction> {
        let decision = self.decide_approval(event).await?;
        match decision {
            accepted @ (ApprovalDecision::Accept
            | ApprovalDecision::AcceptForSession
            | ApprovalDecision::AcceptAlways) => Some(ApprovalHookAction::Accept(accepted)),
            ApprovalDecision::Decline | ApprovalDecision::Cancel => {
                let count = self.denial_count.fetch_add(1, Ordering::AcqRel) + 1;
                if count <= self.max_soft_denials {
                    Some(ApprovalHookAction::SoftDecline {
                        feedback: SOFT_DECLINE_FEEDBACK.to_string(),
                    })
                } else {
                    Some(ApprovalHookAction::Abort {
                        reason: format!(
                            "exceeded unauthorized command denial limit ({})",
                            self.max_soft_denials
                        ),
                    })
                }
            }
        }
    }
}

// Explicit host env boundary: augments child PATH and pins `ASSETIWEAVE_HOME` so the child `aiwc`
// reads the same host-local `.runtime/cli-policy.key`.
#[allow(clippy::disallowed_methods)]
fn build_channel_a_env(token: &str, aiwc_bin: &Path, home_dir: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    env.insert(AIWC_POLICY_TOKEN_ENV.to_string(), token.to_string());
    env.insert(
        AIWC_BIN_ENV.to_string(),
        aiwc_bin.to_string_lossy().to_string(),
    );
    env.insert(
        "ASSETIWEAVE_HOME".to_string(),
        home_dir.to_string_lossy().to_string(),
    );
    if let Some(updated_path) =
        build_path_with_binary_dir(aiwc_bin, std::env::var_os("PATH").as_deref())
    {
        env.insert(
            "PATH".to_string(),
            updated_path.to_string_lossy().to_string(),
        );
    }
    env
}

enum ProxyTurnDirective {
    CallCli { argv: Vec<String> },
    CallCliBatch { commands: Vec<Vec<String>> },
    InvalidBatch { message: String },
    Final { text: String },
}

fn parse_argv_array(value: &serde_json::Value) -> Option<Vec<String>> {
    let items = value.as_array()?;
    let argv: Vec<String> = items
        .iter()
        .filter_map(serde_json::Value::as_str)
        .map(ToString::to_string)
        .collect();
    (!argv.is_empty() && argv.len() == items.len()).then_some(argv)
}

fn parse_proxy_turn_directive(raw_text: &str) -> ProxyTurnDirective {
    if let Ok(val) = parse_json_payload::<serde_json::Value>(raw_text) {
        match val.get("action").and_then(serde_json::Value::as_str) {
            Some("call_cli") => {
                if let Some(argv) = val.get("argv").and_then(parse_argv_array) {
                    return ProxyTurnDirective::CallCli { argv };
                }
            }
            Some("call_cli_batch") => {
                let Some(items) = val.get("commands").and_then(serde_json::Value::as_array) else {
                    return ProxyTurnDirective::InvalidBatch {
                        message: "call_cli_batch requires a non-empty 'commands' array".to_string(),
                    };
                };
                if items.is_empty() {
                    return ProxyTurnDirective::InvalidBatch {
                        message: "call_cli_batch requires at least 1 command".to_string(),
                    };
                }
                if items.len() > MAX_BATCH_CLI_COMMANDS {
                    return ProxyTurnDirective::InvalidBatch {
                        message: format!(
                            "call_cli_batch allows at most {MAX_BATCH_CLI_COMMANDS} commands per step (got {}); split into smaller batches",
                            items.len()
                        ),
                    };
                }
                let mut commands = Vec::with_capacity(items.len());
                for item in items {
                    let Some(argv) = parse_argv_array(item) else {
                        return ProxyTurnDirective::InvalidBatch {
                            message: "each entry in call_cli_batch.commands must be a non-empty array of strings".to_string(),
                        };
                    };
                    commands.push(argv);
                }
                return ProxyTurnDirective::CallCliBatch { commands };
            }
            Some("final") => {
                if let Some(payload) = val.get("payload") {
                    let text = match payload {
                        serde_json::Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    return ProxyTurnDirective::Final { text };
                }
            }
            _ => {}
        }
    }
    ProxyTurnDirective::Final {
        text: raw_text.to_string(),
    }
}

fn build_repair_prompt(diagnostics: &[String]) -> String {
    let mut out = String::from(
        "Your previous output failed deterministic verification. Fix ONLY the issues below and return the complete corrected JSON output:\n",
    );
    for diag in diagnostics {
        out.push_str("- ");
        out.push_str(diag);
        out.push('\n');
    }
    out
}

fn map_port_error(error: agent_contracts::AgentExecutionPortError) -> AppError {
    AppError::Domain {
        code: error.code().to_string(),
        message: error.to_string(),
        retryable: error.retryable(),
        details: None,
    }
}

/// Runs a bounded exploration loop over Channel A or Channel B with a synchronous verifier.
pub async fn execute_exploration<T, V>(
    ctx: &CapabilityExecContext,
    contract: &CapabilityContract,
    spec: ExplorationSpec,
    mut verify: V,
) -> AppResult<ExplorationResult<T>>
where
    V: FnMut(&str) -> VerificationOutcome<T>,
{
    execute_exploration_async(ctx, contract, spec, |raw| {
        let outcome = verify(raw);
        async move { outcome }
    })
    .await
}

/// Runs a bounded exploration loop over Channel A or Channel B with an async verifier
/// so DB-backed truth checks stay inside the in-session repair-once loop.
pub async fn execute_exploration_async<T, V, Fut>(
    ctx: &CapabilityExecContext,
    contract: &CapabilityContract,
    spec: ExplorationSpec,
    mut verify: V,
) -> AppResult<ExplorationResult<T>>
where
    V: FnMut(&str) -> Fut,
    Fut: std::future::Future<Output = VerificationOutcome<T>>,
{
    let started = Instant::now();
    let binding = resolve_capability_binding(ctx.kernel(), contract).await?;
    let port = ctx.kernel().agent_execution_port();
    let candidates = port.list_binding_candidates().await;
    let capabilities = candidates
        .iter()
        .find(|c| c.provider_instance_id.as_ref() == Some(&binding.instance_id))
        .map(|c| c.capabilities.clone())
        .unwrap_or_default();

    let (aiwc_bin, channel_fallback_reason) =
        if capabilities.supports_ephemeral_session && capabilities.supports_tool_approval {
            let probe: Arc<dyn AiwcBinaryProbe> = spec
                .binary_probe_override
                .clone()
                .unwrap_or_else(|| Arc::new(HostAiwcBinaryProbe));
            let override_bin = spec.aiwc_bin_override.clone();
            let home_dir = ctx.kernel().config().home_dir.clone();
            let resolution = tokio::task::spawn_blocking(move || {
                resolve_compatible_aiwc_bin(override_bin.as_deref(), &home_dir, probe.as_ref())
            })
            .await
            .unwrap_or_else(|err| AiwcBinaryResolution::Fallback {
                reason: format!("aiwc_probe_join_error: {err}"),
            });
            match resolution {
                AiwcBinaryResolution::Compatible(bin) => (Some(bin), None),
                AiwcBinaryResolution::Fallback { reason } => (None, Some(reason)),
            }
        } else {
            (None, None)
        };
    let channel = select_exploration_channel(&capabilities, aiwc_bin.as_deref());

    let scope = CliPolicyScope {
        capability_id: spec.capability_id.as_str().to_string(),
        allowed_commands: spec.allowed_commands.clone(),
        max_output_bytes: spec.max_output_bytes,
        expires_at_unix_secs: Some(chrono::Utc::now().timestamp() + spec.token_ttl_secs),
    };

    let scope_guard = capabilities.supports_ephemeral_session.then(|| {
        ScopedEphemeralGuard::new(
            port.clone(),
            format!(
                "ai-explore-{}-{}",
                spec.capability_id.as_str(),
                uuid::Uuid::new_v4()
            ),
        )
    });

    let result = match channel {
        ExplorationChannel::ControlledAcpSandbox => {
            let bin = aiwc_bin.expect("Channel A requires aiwc binary");
            run_channel_a(
                ctx,
                contract,
                &binding,
                &spec,
                scope,
                &bin,
                scope_guard.as_ref(),
                started,
                &mut verify,
            )
            .await
        }
        ExplorationChannel::InProcessProxyFallback => {
            run_channel_b(
                ctx,
                contract,
                &binding,
                &spec,
                scope,
                channel_fallback_reason,
                scope_guard.as_ref(),
                started,
                &mut verify,
            )
            .await
        }
    };

    if let Some(guard) = scope_guard {
        if let Err(cleanup_err) = guard.close().await {
            tracing::warn!(%cleanup_err, "scoped ephemeral teardown failed after exploration run");
        }
    }

    result
}

#[allow(clippy::too_many_arguments)]
async fn run_channel_a<T, V, Fut>(
    ctx: &CapabilityExecContext,
    contract: &CapabilityContract,
    binding: &asset_core::contracts::agents::ResolvedAiBinding,
    spec: &ExplorationSpec,
    scope: CliPolicyScope,
    aiwc_bin: &Path,
    scope_guard: Option<&ScopedEphemeralGuard>,
    started: Instant,
    verify: &mut V,
) -> AppResult<ExplorationResult<T>>
where
    V: FnMut(&str) -> Fut,
    Fut: std::future::Future<Output = VerificationOutcome<T>>,
{
    let home_dir = &ctx.kernel().config().home_dir;
    let key = load_or_create_cli_policy_key(home_dir)?;
    let token = ctx.cli_policies().issue_sealed(scope, &key)?;
    let extra_env = build_channel_a_env(&token, aiwc_bin, home_dir);
    let approval_hook: Arc<dyn AgentExecutionApprovalHook> = Arc::new(
        PolicyCliApprovalHook::new(
            spec.capability_id.clone(),
            token.clone(),
            Arc::clone(ctx.cli_policies()),
            Arc::new(DefaultFollowAccountPolicy),
        )
        .with_aiwc_bin(aiwc_bin.to_path_buf()),
    );

    let port = ctx.kernel().agent_execution_port();
    let mut messages = vec![InferenceMessage::user_text(&spec.initial_prompt)];
    let mut current_prompt = spec.initial_prompt.clone();
    let mut repair_attempts: u8 = 0;
    let mut steps_taken: usize = 0;

    let outcome = loop {
        steps_taken += 1;
        let mode = scope_guard.map_or(AgentExecutionMode::OneShot, ScopedEphemeralGuard::mode);
        let request = AgentExecutionRequest {
            execution_id: format!("ai-explore-a-{}", uuid::Uuid::new_v4()),
            target: AgentExecutionTarget::for_instance(binding.instance_id.clone())
                .with_model(binding.model.clone()),
            purpose: spec.slot.purpose(),
            mode,
            prompt: current_prompt.clone(),
            structured_input: Some(InferenceInput {
                system_instruction: spec.system_instruction.clone(),
                messages: messages.clone(),
                tools: Vec::new(),
                response_format: None,
                max_output_tokens: None,
                temperature: None,
            }),
            limits: AgentExecutionLimits::default(),
            extra_env: extra_env.clone(),
            approval_hook: Some(Arc::clone(&approval_hook)),
            cancellation: ctx.cancellation().clone(),
            observer: None,
        };

        let response = match port.execute(request).await {
            Ok(resp) => resp,
            Err(err) => {
                break Err(map_port_error(err));
            }
        };
        if is_repair_forbidden_response(&response) {
            break Err(truncated_error(contract));
        }

        match verify(&response.text).await {
            VerificationOutcome::Valid(output) => {
                break Ok(ExplorationResult {
                    output,
                    channel: ExplorationChannel::ControlledAcpSandbox,
                    channel_fallback_reason: None,
                    meta: build_meta(binding, response, repair_attempts, started),
                    steps_taken,
                });
            }
            VerificationOutcome::NeedsRepair { diagnostics } => {
                if repair_attempts >= spec.max_repair_attempts {
                    break Err(invalid_output_error(
                        contract,
                        repair_attempts,
                        &diagnostics,
                    ));
                }
                repair_attempts += 1;
                let repair = build_repair_prompt(&diagnostics);
                messages.push(InferenceMessage::assistant_text(&response.text));
                messages.push(InferenceMessage::user_text(&repair));
                current_prompt = repair;
            }
        }
    };

    ctx.cli_policies().revoke(&token);
    outcome
}

#[allow(clippy::too_many_arguments)]
async fn run_channel_b<T, V, Fut>(
    ctx: &CapabilityExecContext,
    contract: &CapabilityContract,
    binding: &asset_core::contracts::agents::ResolvedAiBinding,
    spec: &ExplorationSpec,
    scope: CliPolicyScope,
    channel_fallback_reason: Option<String>,
    scope_guard: Option<&ScopedEphemeralGuard>,
    started: Instant,
    verify: &mut V,
) -> AppResult<ExplorationResult<T>>
where
    V: FnMut(&str) -> Fut,
    Fut: std::future::Future<Output = VerificationOutcome<T>>,
{
    let port = ctx.kernel().agent_execution_port();
    let protocol_hint = format!(
        "{}\n\nRespond with JSON ONLY using one of three envelopes:\n\
         1. {{\"action\":\"call_cli\",\"argv\":[\"conversation\",\"outline\",\"<id>\"]}}\n\
         2. {{\"action\":\"call_cli_batch\",\"commands\":[[\"conversation\",\"outline\",\"<id>\"],[\"conversation\",\"card\",\"get\",\"<card_id>\"]]}} (max {MAX_BATCH_CLI_COMMANDS} commands per step)\n\
         3. {{\"action\":\"final\",\"payload\":{{...}}}}",
        spec.system_instruction.as_deref().unwrap_or("")
    );
    let mut messages = vec![InferenceMessage::user_text(&spec.initial_prompt)];
    let mut current_prompt = spec.initial_prompt.clone();
    let mut repair_attempts: u8 = 0;
    let mut steps_taken: usize = 0;

    loop {
        if steps_taken >= spec.max_steps {
            return Err(AppError::Domain {
                code: "exploration_step_budget_exceeded".to_string(),
                message: format!(
                    "capability '{}' exceeded exploration step budget ({})",
                    contract.id.as_str(),
                    spec.max_steps
                ),
                retryable: false,
                details: None,
            });
        }
        steps_taken += 1;
        let mode = scope_guard.map_or(AgentExecutionMode::OneShot, ScopedEphemeralGuard::mode);
        let request = AgentExecutionRequest {
            execution_id: format!("ai-explore-b-{}", uuid::Uuid::new_v4()),
            target: AgentExecutionTarget::for_instance(binding.instance_id.clone())
                .with_model(binding.model.clone()),
            purpose: spec.slot.purpose(),
            mode,
            prompt: current_prompt.clone(),
            structured_input: Some(InferenceInput {
                system_instruction: Some(protocol_hint.clone()),
                messages: messages.clone(),
                tools: Vec::new(),
                response_format: None,
                max_output_tokens: None,
                temperature: None,
            }),
            limits: AgentExecutionLimits::default(),
            extra_env: BTreeMap::new(),
            approval_hook: None,
            cancellation: ctx.cancellation().clone(),
            observer: None,
        };

        let response = match port.execute(request).await {
            Ok(resp) => resp,
            Err(err) => {
                return Err(map_port_error(err));
            }
        };
        if is_repair_forbidden_response(&response) {
            return Err(truncated_error(contract));
        }

        match parse_proxy_turn_directive(&response.text) {
            ProxyTurnDirective::CallCli { argv } => {
                messages.push(InferenceMessage::assistant_text(&response.text));
                let tool_feedback = match execute_in_process_cli(ctx, &scope, &argv).await {
                    Ok(res) => serde_json::json!({
                        "ok": true,
                        "argv": argv,
                        "truncated": res.truncated,
                        "totalBytes": res.total_bytes,
                        "output": res.output,
                    }),
                    Err(err) => serde_json::json!({
                        "ok": false,
                        "argv": argv,
                        "errorCode": err.code(),
                        "errorMessage": err.to_string(),
                    }),
                };
                let next_prompt = format!("CLI_RESULT:\n{tool_feedback}");
                messages.push(InferenceMessage::user_text(&next_prompt));
                current_prompt = next_prompt;
            }
            ProxyTurnDirective::CallCliBatch { commands } => {
                messages.push(InferenceMessage::assistant_text(&response.text));
                let mut remaining = scope
                    .max_output_bytes
                    .min(IN_PROCESS_DEFAULT_MAX_OUTPUT_BYTES);
                let mut results = Vec::with_capacity(commands.len());
                for argv in commands {
                    let allowed = normalize_cli_argv_for_policy(&argv)
                        .ok()
                        .is_some_and(|norm| {
                            is_command_allowed_at(&scope, &norm, chrono::Utc::now().timestamp())
                        });
                    if !allowed {
                        results.push(serde_json::json!({
                            "ok": false,
                            "argv": argv,
                            "errorCode": "POLICY_DENIED",
                            "errorMessage": format!(
                                "command '{}' is not allowed by capability '{}' policy scope",
                                argv.join(" "),
                                scope.capability_id
                            ),
                        }));
                        continue;
                    }
                    if remaining == 0 {
                        results.push(serde_json::json!({
                            "ok": false,
                            "argv": argv,
                            "errorCode": "OUTPUT_BUDGET_EXHAUSTED",
                            "errorMessage": "shared batch output budget exhausted",
                        }));
                        continue;
                    }
                    let mut item_scope = scope.clone();
                    item_scope.max_output_bytes = remaining;
                    match execute_in_process_cli(ctx, &item_scope, &argv).await {
                        Ok(res) => {
                            remaining = remaining.saturating_sub(res.output.len());
                            results.push(serde_json::json!({
                                "ok": true,
                                "argv": argv,
                                "truncated": res.truncated,
                                "totalBytes": res.total_bytes,
                                "output": res.output,
                            }));
                        }
                        Err(err) => {
                            results.push(serde_json::json!({
                                "ok": false,
                                "argv": argv,
                                "errorCode": err.code(),
                                "errorMessage": err.to_string(),
                            }));
                        }
                    }
                }
                let next_prompt =
                    format!("CLI_BATCH_RESULT:\n{}", serde_json::Value::Array(results));
                messages.push(InferenceMessage::user_text(&next_prompt));
                current_prompt = next_prompt;
            }
            ProxyTurnDirective::InvalidBatch { message } => {
                messages.push(InferenceMessage::assistant_text(&response.text));
                let next_prompt = format!(
                    "CLI_BATCH_ERROR:\n{}",
                    serde_json::json!({
                        "ok": false,
                        "errorCode": "INVALID_BATCH",
                        "errorMessage": message,
                    })
                );
                messages.push(InferenceMessage::user_text(&next_prompt));
                current_prompt = next_prompt;
            }
            ProxyTurnDirective::Final { text } => match verify(&text).await {
                VerificationOutcome::Valid(output) => {
                    return Ok(ExplorationResult {
                        output,
                        channel: ExplorationChannel::InProcessProxyFallback,
                        channel_fallback_reason: channel_fallback_reason.clone(),
                        meta: build_meta(binding, response, repair_attempts, started),
                        steps_taken,
                    });
                }
                VerificationOutcome::NeedsRepair { diagnostics } => {
                    if repair_attempts >= spec.max_repair_attempts {
                        return Err(invalid_output_error(
                            contract,
                            repair_attempts,
                            &diagnostics,
                        ));
                    }
                    repair_attempts += 1;
                    let repair = build_repair_prompt(&diagnostics);
                    messages.push(InferenceMessage::assistant_text(&response.text));
                    messages.push(InferenceMessage::user_text(&repair));
                    current_prompt = repair;
                }
            },
        }
    }
}

fn build_meta(
    binding: &asset_core::contracts::agents::ResolvedAiBinding,
    response: AgentExecutionResponse,
    repair_attempts: u8,
    started: Instant,
) -> OrchestrationExecutionMeta {
    OrchestrationExecutionMeta {
        instance_id: response
            .resolved_instance_id
            .unwrap_or_else(|| binding.instance_id.clone()),
        requested_model: response.requested_model.or_else(|| binding.model.clone()),
        structured_output_mode: response.structured_output_mode,
        stop_reason: response.stop_reason,
        repair_attempts,
        usage: response.usage,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

fn truncated_error(contract: &CapabilityContract) -> AppError {
    AppError::Domain {
        code: "output_truncated".to_string(),
        message: format!(
            "capability '{}' output was truncated (stop_reason=length); refusing repair-once",
            contract.id.as_str()
        ),
        retryable: false,
        details: None,
    }
}

fn invalid_output_error(
    contract: &CapabilityContract,
    repair_attempts: u8,
    diagnostics: &[String],
) -> AppError {
    AppError::Domain {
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
    }
}

#[cfg(test)]
#[path = "exploration_tests.rs"]
mod tests;
