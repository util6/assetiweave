//! Codex first-party native driver: probing, model discovery, usage and session factory.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    time::Duration,
};

use agent_contracts::{
    is_default_model_sentinel, DriverKind, ModelDescriptor, ModelSelection, ProbeMode,
    ProviderAdapter, ProviderAuthStatus, ProviderCapabilities, ProviderError, ProviderHealthState,
    ProviderInstanceConfig, ProviderOptionChoice, ProviderOptionDescriptor, ProviderSession,
    ProviderStatusSnapshot, SelectionTransitionPlan, SelectionTransitionRequest,
    SelectionTransitionStrategy, UsageLimitsSnapshot, UsageReadPermit,
};
use async_trait::async_trait;
use serde_json::Value;
use tokio::process::Command;

use super::{
    home::{
        codex_home_launch_args, expand_portable_path, materialize_codex_shadow_home,
        resolve_codex_home_layout, CodexHomeLayout,
    },
    protocol::CodexProtocol,
    session::{preferred_rate_limits, CodexSession},
    usage::codex_usage_limits,
};
use crate::drivers::codex::home::CodexHomeError;
use crate::sandbox::{
    app_cache_root, build_child_environment, plan_layout, sandbox_layout_for, ProbeScratchDir,
    SandboxPlan,
};

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// `codex app-server` answers `initialize` only after it has read the host account state, so a
/// real machine routinely needs 12-18s and occasionally more when the host is busy. The old 20s
/// cap made an active probe flap between `Ready` and `Error` on the same machine, so the bound is
/// calibrated to the measured worst case instead of cutting a healthy handshake short.
const PROBE_TIMEOUT: Duration = Duration::from_secs(60);

/// Declarative capabilities advertised by the Codex driver.
pub(super) fn codex_capabilities() -> ProviderCapabilities {
    ProviderCapabilities {
        supports_streaming: true,
        supports_reasoning_stream: true,
        supports_tool_output_stream: true,
        supports_tool_approval: true,
        supports_file_read_approval: true,
        supports_file_change_approval: true,
        supports_structured_questions: true,
        supports_agent_session: true,
        supports_native_resume: true,
        supports_promptless_resume: false,
        supports_native_session_list: false,
        supports_native_session_delete: false,
        supports_thread_snapshot: true,
        supports_conversation_rollback: true,
        supports_native_fork: true,
        supports_worktree_isolation: false,
        supports_native_subagents: true,
        subagents_read_only: false,
        supports_background_work_wait: true,
        supports_usage_query: true,
        supports_turn_token_usage: true,
        supports_plan_mode: true,
        emits_proposed_plan: true,
        supports_interrupt: true,
        supports_active_steering: true,
        supports_steering_by_restart: true,
        supports_text_generation: true,
        supports_stateless_inference: false,
        supports_native_system_instruction: false,
        supports_native_structured_output: false,
        supports_mcp_tools: true,
        // `thread/start { ephemeral: true }` keeps a one-shot turn entirely in memory, so the
        // driver natively satisfies the traceless-execution requirement.
        supports_ephemeral_session: true,
        supports_image_input: true,
        supports_audio_input: false,
        supports_embedded_context: true,
        native_permission_enforcement: true,
        supported_permission_modes: vec![
            agent_contracts::PermissionMode::Supervised,
            agent_contracts::PermissionMode::AutoAcceptEdits,
            agent_contracts::PermissionMode::Auto,
            agent_contracts::PermissionMode::FullAccess,
        ],
        max_recommended_handoff_chars: None,
        // Overwritten per snapshot: a native driver's declaration is bound to the detected
        // binary version, so it is only confirmed while that version is known.
        probe_state: agent_contracts::CapabilityProbeState::Unprobed,
    }
}

/// Binds the driver's declarative capability table to the detected binary version.
///
/// The table is a pure function of the runtime release, so it is confirmed only while
/// that release is actually known; with no detected version there is nothing to bind
/// the verdicts to and the snapshot stays unprobed.
fn declared_capabilities(version: Option<&str>) -> ProviderCapabilities {
    ProviderCapabilities {
        probe_state: crate::primitives::declared_probe_state(version),
        ..codex_capabilities()
    }
}

/// First-party Codex App Server driver.
#[derive(Clone, Debug)]
pub struct CodexDriver {
    host_home: PathBuf,
}

impl Default for CodexDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl CodexDriver {
    /// Creates a driver rooted at the current user's home directory.
    pub fn new() -> Self {
        Self {
            host_home: dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
        }
    }

    /// Creates a driver with an explicit host home (tests and headless CLI).
    pub fn with_host_home(host_home: impl Into<PathBuf>) -> Self {
        Self {
            host_home: host_home.into(),
        }
    }

    fn layout(&self, config: &ProviderInstanceConfig) -> CodexHomeLayout {
        resolve_codex_home_layout(config, &self.host_home)
    }

    fn resolve_binary(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, ProviderError> {
        if let Some(override_path) = config.binary_override_path.as_ref() {
            let path = expand_portable_path(override_path.as_str(), &self.host_home);
            return if path.is_file() {
                Ok(path)
            } else {
                Err(ProviderError::RuntimeUnavailable {
                    message: format!(
                        "Configured Codex binary '{}' does not exist.",
                        path.display()
                    ),
                })
            };
        }
        which::which("codex").map_err(|_| ProviderError::RuntimeUnavailable {
            message: "Codex CLI was not found on PATH. Install Codex or set a binary path."
                .to_string(),
        })
    }

    fn environment(
        &self,
        config: &ProviderInstanceConfig,
        layout: &CodexHomeLayout,
    ) -> HashMap<String, String> {
        // The environment is built by the shared sandbox seam, exactly like every other driver.
        // The plan pins nothing under any layout, so the host's own `HOME` and `XDG_*` reach
        // the child untouched; only `CODEX_HOME` below separates one account from another.
        let host: BTreeMap<String, String> = std::env::vars().collect();
        let mut env: HashMap<String, String> =
            build_child_environment(&host, config, &self.plan(config))
                .into_iter()
                .collect();
        env.insert(
            "CODEX_HOME".to_string(),
            layout.process_home().to_string_lossy().to_string(),
        );
        env.insert(
            "CODEX_INTERNAL_ORIGINATOR_OVERRIDE".to_string(),
            "assetiweave".to_string(),
        );
        env
    }

    /// Directory plan for this instance.
    ///
    /// Codex keeps its own state in `CODEX_HOME`, which this driver injects itself. The sandbox
    /// plan therefore never pins `HOME` or `XDG_*`: it only tells the driver where the managed
    /// scratch directories live.
    fn plan(&self, config: &ProviderInstanceConfig) -> SandboxPlan {
        plan_layout(
            &app_cache_root(),
            &config.instance_id,
            sandbox_layout_for(config.storage_layout),
            Some(&self.host_home),
            None,
        )
    }

    /// Creates the managed directories this instance needs before a child starts.
    fn prepare_sandbox(&self, config: &ProviderInstanceConfig) -> Result<(), ProviderError> {
        let plan = self.plan(config);
        plan.prepare()
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!(
                    "cannot prepare Codex sandbox at {}: {error}",
                    plan.root().display()
                ),
            })
    }

    fn launch_args(layout: &CodexHomeLayout, config: &ProviderInstanceConfig) -> Vec<String> {
        let mut args = codex_home_launch_args(layout);
        args.extend(config.launch_args.iter().cloned());
        args
    }

    async fn binary_version(binary: &Path, env: &HashMap<String, String>) -> Option<String> {
        let output = tokio::time::timeout(
            VERSION_TIMEOUT,
            Command::new(binary)
                .arg("--version")
                .env_clear()
                .envs(env)
                .output(),
        )
        .await
        .ok()?
        .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        text.split_whitespace().last().map(str::to_string)
    }

    fn auth_status(layout: &CodexHomeLayout) -> ProviderAuthStatus {
        if layout.process_home().join("auth.json").is_file() {
            ProviderAuthStatus::Authenticated
        } else {
            ProviderAuthStatus::Unknown
        }
    }

    async fn spawn_protocol(
        &self,
        config: &ProviderInstanceConfig,
        layout: &CodexHomeLayout,
        cwd: &str,
    ) -> Result<CodexProtocol, ProviderError> {
        let binary = self.resolve_binary(config)?;
        let env = self.environment(config, layout);
        let args = Self::launch_args(layout, config);
        CodexProtocol::spawn(&binary.to_string_lossy(), &args, &env, cwd)
    }
}

fn map_models(response: &Value) -> Vec<ModelDescriptor> {
    response
        .get("data")
        .and_then(Value::as_array)
        .map(|models| {
            models
                .iter()
                .filter_map(|model| {
                    let slug = model.get("model").and_then(Value::as_str)?;
                    let name = model
                        .get("displayName")
                        .and_then(Value::as_str)
                        .unwrap_or(slug);
                    let mut descriptor = ModelDescriptor::simple(slug, name);
                    descriptor.is_default = model
                        .get("isDefault")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let efforts = model
                        .get("supportedReasoningEfforts")
                        .and_then(Value::as_array)
                        .map(|efforts| {
                            efforts
                                .iter()
                                .filter_map(|effort| {
                                    let id =
                                        effort.get("reasoningEffort").and_then(Value::as_str)?;
                                    let default =
                                        model.get("defaultReasoningEffort").and_then(Value::as_str)
                                            == Some(id);
                                    Some(ProviderOptionChoice {
                                        id: id.to_string(),
                                        label: effort_label(id),
                                        description: None,
                                        is_default: default,
                                    })
                                })
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    if !efforts.is_empty() {
                        let current = model
                            .get("defaultReasoningEffort")
                            .and_then(Value::as_str)
                            .map(str::to_string);
                        descriptor
                            .option_descriptors
                            .push(ProviderOptionDescriptor::Select {
                                id: "reasoningEffort".to_string(),
                                label: "Reasoning".to_string(),
                                description: None,
                                options: efforts,
                                current_value: current,
                                role: None,
                            });
                    }
                    Some(descriptor)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn effort_label(id: &str) -> String {
    match id {
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Extra High",
        _ => id,
    }
    .to_string()
}

/// Returns true when a probe failure means "this account cannot be used", not
/// "this build does not expose the method".
///
/// Optional account-metadata calls (`account/read`, `account/rateLimits/read`) are allowed
/// to fail on app-server builds or gateways that do not serve them; the shared failure
/// taxonomy decides whether the text is an authentication problem. Reusing
/// [`classify_failure`] keeps the Codex probe aligned with every other driver instead of
/// hand-listing a second set of auth phrases.
fn is_authentication_failure(error: &ProviderError) -> bool {
    match error {
        ProviderError::AuthRequired { .. } => true,
        ProviderError::Protocol { message, .. } => matches!(
            crate::primitives::classify_failure(message),
            ProviderError::AuthRequired { .. }
        ),
        _ => false,
    }
}

/// Health state a failed active probe lands in.
///
/// Authentication failures stay `Warning` (the runtime works, the account does not);
/// everything else — including an auth-class error on an optional call, which is surfaced
/// as [`ProviderError::Protocol`] — is an engine-level `Error`.
fn probe_failure_state(_error: &ProviderError) -> ProviderHealthState {
    ProviderHealthState::Error
}

struct CodexProbe {
    version: Option<String>,
    models: Vec<ModelDescriptor>,
    usage: Option<UsageLimitsSnapshot>,
    account_type: Option<String>,
}

async fn run_probe(
    driver: &CodexDriver,
    config: &ProviderInstanceConfig,
    include_usage: bool,
) -> Result<CodexProbe, ProviderError> {
    let layout = driver.layout(config);
    materialize_codex_shadow_home(&layout).map_err(home_error)?;
    driver.prepare_sandbox(config)?;
    // Handshakes run in a throw-away empty directory: the app-server must not discover the
    // user's project files, and the directory is deleted when the probe finishes.
    let scratch = ProbeScratchDir::create(&app_cache_root());
    let protocol = driver
        .spawn_protocol(config, &layout, &scratch.cwd())
        .await?;
    let initialized = tokio::time::timeout(
        PROBE_TIMEOUT,
        protocol.request(
            "initialize",
            serde_json::json!({
                "clientInfo": {
                    "name": "assetiweave",
                    "title": "AssetIWeave",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": { "experimentalApi": true },
            }),
        ),
    )
    .await
    .map_err(|_| ProviderError::Timeout {
        message: "Codex App Server did not answer initialize.".to_string(),
    })??;
    protocol.notify("initialized", Value::Null)?;

    let version = match initialized
        .get("userAgent")
        .and_then(Value::as_str)
        .and_then(parse_user_agent_version)
    {
        Some(version) => Some(version.to_string()),
        None => match driver.resolve_binary(config) {
            Ok(binary) => {
                let env = driver.environment(config, &layout);
                CodexDriver::binary_version(&binary, &env).await
            }
            Err(_) => None,
        },
    };

    // `account/read` also resolves the account's workspace routing. Hosts that front Codex
    // with a gateway answer it with `workspace routing discovery timed out`, which is an
    // account-metadata problem, not an engine problem: `initialize` and `model/list` below
    // already prove the app server works, so that transport failure degrades to the
    // on-disk auth state instead of marking a usable engine as `Error` (issue 388 gate).
    //
    // An authentication failure is *not* such a metadata problem: degrading it would report
    // a signed-out instance as Ready, so it propagates and turns the probe into `Error`.
    let account = match protocol
        .request("account/read", serde_json::json!({}))
        .await
    {
        Ok(account) => account,
        Err(error) if is_authentication_failure(&error) => {
            protocol.kill().await;
            return Err(error);
        }
        Err(error) => {
            tracing::warn!(
                action = "codex.probe.account_read_degraded",
                error = %error,
                "account/read failed; falling back to the on-disk auth state"
            );
            Value::Null
        }
    };
    let account_type = account
        .get("account")
        .and_then(|account| account.get("type"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if account_type.is_none()
        && account
            .get("requiresOpenaiAuth")
            .and_then(Value::as_bool)
            .unwrap_or(false)
    {
        protocol.kill().await;
        return Err(ProviderError::AuthRequired {
            message: "Codex CLI is not authenticated. Run `codex login` for this instance."
                .to_string(),
            requires_sign_in: true,
        });
    }

    let mut models = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut params = serde_json::Map::new();
        if let Some(cursor) = cursor.take() {
            params.insert("cursor".to_string(), Value::String(cursor));
        }
        let page = protocol
            .request("model/list", Value::Object(params))
            .await?;
        models.extend(map_models(&page));
        cursor = page
            .get("nextCursor")
            .and_then(Value::as_str)
            .map(str::to_string);
        if cursor.is_none() {
            break;
        }
    }

    let usage = if include_usage {
        // Rate limits are telemetry, not health, so a gateway that has no `workspace
        // routing` endpoint must not fail the probe. Authentication failures are different:
        // they mean the account cannot be used at all, so they propagate.
        match protocol
            .request("account/rateLimits/read", Value::Null)
            .await
        {
            Ok(response) => preferred_rate_limits(&response)
                .map(|limits| codex_usage_limits(&limits, chrono::Utc::now())),
            Err(error) if is_authentication_failure(&error) => {
                protocol.kill().await;
                return Err(error);
            }
            Err(error) => {
                tracing::debug!(
                    action = "codex.probe.rate_limits_skipped",
                    error = %error,
                    "optional rate-limit read failed; keeping the engine healthy"
                );
                None
            }
        }
    } else {
        None
    };
    protocol.kill().await;

    Ok(CodexProbe {
        version,
        models,
        usage,
        account_type,
    })
}

/// Extracts the bare version from the app-server `userAgent`.
///
/// Real payloads look like
/// `codex_cli_rs/0.174.0 (Mac OS 27.2.1; arm64) xterm-256color (assetiweave; 0.7.0)`, so the
/// version is the first whitespace-delimited token after the program name rather than
/// "everything after the last slash".
fn parse_user_agent_version(agent: &str) -> Option<String> {
    let rest = agent.split('/').nth(1)?;
    rest.split_whitespace()
        .next()
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

fn home_error(error: CodexHomeError) -> ProviderError {
    match error {
        CodexHomeError::Io { .. } => ProviderError::RuntimeUnavailable {
            message: error.to_string(),
        },
        _ => ProviderError::Validation {
            message: error.to_string(),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn unavailable_status(
    config: &ProviderInstanceConfig,
    installed: bool,
    version: Option<String>,
    auth_status: ProviderAuthStatus,
    state: ProviderHealthState,
    error_code: Option<String>,
    message: String,
    retryable: Option<bool>,
    cooldown_until: Option<chrono::DateTime<chrono::Utc>>,
) -> ProviderStatusSnapshot {
    ProviderStatusSnapshot {
        instance_id: config.instance_id.clone(),
        driver: DriverKind::Codex,
        display_name: config.display_name.clone(),
        enabled: config.enabled,
        installed,
        available: false,
        state,
        auth_status,
        account_identifier: config.account_identifier.clone(),
        version,
        probed_version: None,
        probed_config_fingerprint: None,
        capabilities: ProviderCapabilities::default(),
        models: Vec::new(),
        models_retained: false,
        usage_limits: None,
        checked_at: chrono::Utc::now(),
        error_code,
        message: Some(message),
        retryable,
        cooldown_until,
        model_verifications: Default::default(),
        last_probe_session: None,
    }
}

#[async_trait]
impl ProviderAdapter for CodexDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::Codex
    }

    async fn capabilities(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        Ok(codex_capabilities())
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        if !config.enabled {
            return Ok(unavailable_status(
                config,
                false,
                None,
                ProviderAuthStatus::Unknown,
                ProviderHealthState::Disabled,
                None,
                "Codex instance is disabled.".to_string(),
                None,
                None,
            ));
        }
        let layout = self.layout(config);
        let binary = match self.resolve_binary(config) {
            Ok(binary) => binary,
            Err(error) => {
                return Ok(unavailable_status(
                    config,
                    false,
                    None,
                    ProviderAuthStatus::Unknown,
                    ProviderHealthState::Error,
                    Some(error.error_code().to_string()),
                    error.to_string(),
                    Some(error.is_retryable()),
                    error.resets_at(),
                ))
            }
        };
        let env = self.environment(config, &layout);
        let version = CodexDriver::binary_version(&binary, &env).await;

        if mode == ProbeMode::Passive {
            return Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::Codex,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                // Passive probe never handshakes or verifies credentials.
                state: ProviderHealthState::Warning,
                auth_status: CodexDriver::auth_status(&layout),
                account_identifier: config.account_identifier.clone(),
                version,
                probed_version: None,
                probed_config_fingerprint: None,
                capabilities: ProviderCapabilities::default(),
                models: Vec::new(),
                models_retained: false,
                usage_limits: None,
                checked_at: chrono::Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            });
        }

        match run_probe(self, config, true).await {
            Ok(probe) => Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::Codex,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                state: ProviderHealthState::Ready,
                auth_status: if probe.account_type.is_some() {
                    ProviderAuthStatus::Authenticated
                } else {
                    CodexDriver::auth_status(&layout)
                },
                account_identifier: config.account_identifier.clone(),
                capabilities: declared_capabilities(
                    probe.version.as_deref().or(version.as_deref()),
                ),
                probed_version: probe.version.clone().or_else(|| version.clone()),
                probed_config_fingerprint: None,
                version: probe.version.clone().or(version),
                models: probe.models,
                models_retained: false,
                usage_limits: probe.usage,
                checked_at: chrono::Utc::now(),
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            }),
            Err(error) => {
                if is_authentication_failure(&error) {
                    Ok(unavailable_status(
                        config,
                        true,
                        version,
                        ProviderAuthStatus::Unauthenticated,
                        ProviderHealthState::Error,
                        Some("auth_required".to_string()),
                        error.to_string(),
                        Some(false),
                        None,
                    ))
                } else {
                    Ok(unavailable_status(
                        config,
                        true,
                        version,
                        CodexDriver::auth_status(&layout),
                        probe_failure_state(&error),
                        Some(error.error_code().to_string()),
                        error.to_string(),
                        Some(error.is_retryable()),
                        error.resets_at(),
                    ))
                }
            }
        }
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        let probe = run_probe(self, config, false).await?;
        Ok(probe.models)
    }

    async fn read_usage_limits(
        &self,
        config: &ProviderInstanceConfig,
        _permit: UsageReadPermit,
    ) -> Result<Option<UsageLimitsSnapshot>, ProviderError> {
        let probe = run_probe(self, config, true).await?;
        Ok(probe.usage)
    }

    async fn plan_selection_transition(
        &self,
        input: SelectionTransitionRequest,
    ) -> Result<SelectionTransitionPlan, ProviderError> {
        let from = self.layout(&input.from_instance);
        let to = self.layout(&input.to_instance);
        if from.continuation_key == to.continuation_key {
            return Ok(SelectionTransitionPlan {
                strategy: SelectionTransitionStrategy::InPlace,
                reason: Some(
                    "Instances share a CODEX_HOME and isolate only auth.json.".to_string(),
                ),
            });
        }
        if from.shared_home == to.shared_home {
            return Ok(SelectionTransitionPlan {
                strategy: SelectionTransitionStrategy::NativeReload,
                reason: Some(
                    "Instances share native Codex session storage; the thread reloads without a handoff summary."
                        .to_string(),
                ),
            });
        }
        Ok(SelectionTransitionPlan {
            strategy: SelectionTransitionStrategy::PortableHandoff,
            reason: Some(
                "Instances use different CODEX_HOME directories, so context must be handed off."
                    .to_string(),
            ),
        })
    }

    async fn open_session(
        &self,
        input: agent_contracts::OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        input
            .instance_config
            .validate()
            .map_err(|error| ProviderError::Validation {
                message: error.to_string(),
            })?;
        if !input.instance_config.enabled {
            return Err(ProviderError::Validation {
                message: "Codex instance is disabled.".to_string(),
            });
        }
        let layout = self.layout(&input.instance_config);
        materialize_codex_shadow_home(&layout).map_err(home_error)?;
        self.prepare_sandbox(&input.instance_config)?;
        let protocol = self
            .spawn_protocol(&input.instance_config, &layout, &input.cwd)
            .await?;
        let session = CodexSession::open(input, protocol, None).await?;
        Ok(Box::new(session))
    }
}

/// Returns the model sent to Codex for a selection, resolving the default sentinel.
pub fn resolved_model(selection: &ModelSelection) -> Option<String> {
    if is_default_model_sentinel(&selection.model) {
        None
    } else {
        Some(selection.model.clone())
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
