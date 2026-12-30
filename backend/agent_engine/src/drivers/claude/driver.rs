//! Claude Code first-party native driver: probing, model catalog, usage and session factory.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

use agent_contracts::{
    DriverKind, ModelDescriptor, ProbeMode, ProviderAdapter, ProviderAuthStatus,
    ProviderCapabilities, ProviderError, ProviderHealthState, ProviderInstanceConfig,
    ProviderSession, ProviderStatusSnapshot, SelectionTransitionPlan, SelectionTransitionRequest,
    SelectionTransitionStrategy, UsageLimitsSnapshot, UsageReadPermit,
};
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::process::Command;

use crate::sandbox::{app_cache_root, ProbeScratchDir};

use super::{
    home::{
        claude_auth_hint, claude_environment, claude_launch_args, expand_portable_path,
        materialize_claude_overlay, resolve_claude_home, ClaudeAuthHint, ClaudeHomeError,
        ClaudeHomeLayout,
    },
    models::with_default,
    options::{compact_args, compact_settings},
    protocol::{ClaudeIncoming, ClaudeProtocol},
    session::ClaudeSession,
    usage::usage_snapshot_from_control,
};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// Declarative capabilities advertised by the Claude driver.
pub(super) fn claude_capabilities() -> ProviderCapabilities {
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
        supports_thread_snapshot: false,
        supports_conversation_rollback: false,
        supports_native_fork: false,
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
        supports_steering_by_restart: false,
        supports_text_generation: true,
        supports_stateless_inference: false,
        supports_native_system_instruction: false,
        supports_native_structured_output: false,
        supports_mcp_tools: true,
        // `--no-session-persistence` keeps a one-shot turn off disk, so the driver natively
        // satisfies the traceless-execution requirement.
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
        ..claude_capabilities()
    }
}

/// First-party Claude Code driver.
#[derive(Clone, Debug)]
pub struct ClaudeDriver {
    host_home: PathBuf,
}

impl Default for ClaudeDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl ClaudeDriver {
    pub fn new() -> Self {
        Self {
            host_home: dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
        }
    }

    pub fn with_host_home(host_home: impl Into<PathBuf>) -> Self {
        Self {
            host_home: host_home.into(),
        }
    }

    fn layout(&self, config: &ProviderInstanceConfig) -> Result<ClaudeHomeLayout, ProviderError> {
        resolve_claude_home(config, &self.host_home).map_err(home_error)
    }

    fn resolve_binary(&self, config: &ProviderInstanceConfig) -> Result<PathBuf, ProviderError> {
        if let Some(override_path) = config.binary_override_path.as_ref() {
            let path = expand_portable_path(override_path.as_str(), &self.host_home);
            return if path.is_file() {
                Ok(path)
            } else {
                Err(ProviderError::RuntimeUnavailable {
                    message: format!(
                        "Configured Claude binary '{}' does not exist.",
                        path.display()
                    ),
                })
            };
        }
        which::which("claude").map_err(|_| ProviderError::RuntimeUnavailable {
            message: "Claude Code CLI was not found on PATH. Install it or set a binary path."
                .to_string(),
        })
    }

    fn environment(
        &self,
        config: &ProviderInstanceConfig,
        layout: &ClaudeHomeLayout,
    ) -> HashMap<String, String> {
        let host = std::env::vars().collect::<HashMap<_, _>>();
        claude_environment(config, layout, &host)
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
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .next()
            .map(str::to_string)
    }

    fn probe_args(config: &ProviderInstanceConfig) -> Vec<String> {
        let mut args = vec![
            "-p".to_string(),
            "--input-format".to_string(),
            "stream-json".to_string(),
            "--output-format".to_string(),
            "stream-json".to_string(),
            "--verbose".to_string(),
            "--permission-mode".to_string(),
            "dontAsk".to_string(),
            "--tools".to_string(),
            String::new(),
            "--settings".to_string(),
            r#"{"disableAllHooks":true}"#.to_string(),
        ];
        args.extend(compact_args(&compact_settings(config)));
        args.extend(config.launch_args.iter().cloned());
        args
    }

    /// Builds the SDK-style `initialize` control request.
    ///
    /// `claude -p --input-format stream-json` only starts once it receives a frame. The
    /// handshake therefore has to be *sent*, not awaited: `initialize` returns the reported
    /// models, account and CLI version without spending a model turn.
    fn initialize_request(request_id: &str) -> Value {
        json!({
            "type": "control_request",
            "request_id": request_id,
            "request": { "subtype": "initialize" },
        })
    }
}

/// Returns true when `frame` answers the `control_request` carrying `request_id`.
fn is_control_response(frame: &Value, request_id: &str) -> bool {
    frame.get("type").and_then(Value::as_str) == Some("control_response")
        && frame
            .get("response")
            .and_then(|response| response.get("request_id"))
            .and_then(Value::as_str)
            == Some(request_id)
}

fn is_system_init(frame: &Value) -> bool {
    frame.get("type").and_then(Value::as_str) == Some("system")
        && frame.get("subtype").and_then(Value::as_str) == Some("init")
}

/// Flattens either handshake frame into one payload with `models` / `account` / version.
fn handshake_payload(frame: &Value) -> Value {
    if frame.get("type").and_then(Value::as_str) == Some("control_response") {
        let response = frame.get("response").cloned().unwrap_or(Value::Null);
        return response.get("response").cloned().unwrap_or(Value::Null);
    }
    frame.clone()
}

struct ClaudeProbe {
    version: Option<String>,
    models: Vec<ModelDescriptor>,
    usage: Option<UsageLimitsSnapshot>,
    authenticated: bool,
}

fn model_from_reported(entry: &Value) -> Option<ModelDescriptor> {
    let slug = entry
        .get("value")
        .or_else(|| entry.get("slug"))
        .and_then(Value::as_str)?
        .trim();
    if slug.is_empty() || slug == "default" {
        return None;
    }
    let name = entry
        .get("displayName")
        .or_else(|| entry.get("name"))
        .and_then(Value::as_str)
        .unwrap_or(slug);
    Some(ModelDescriptor::simple(slug, name))
}

async fn run_probe(
    driver: &ClaudeDriver,
    config: &ProviderInstanceConfig,
    include_usage: bool,
) -> Result<ClaudeProbe, ProviderError> {
    if !config.enabled {
        return Err(ProviderError::Validation {
            message: "Claude instance is disabled.".to_string(),
        });
    }
    let layout = driver.layout(config)?;
    materialize_claude_overlay(&layout).map_err(home_error)?;
    let binary = driver.resolve_binary(config)?;
    let env = driver.environment(config, &layout);
    // The handshake runs in a throw-away empty directory so the agent never reads the
    // user's project files, and it is removed as soon as the probe settles.
    let scratch = ProbeScratchDir::create(&app_cache_root());
    let protocol = ClaudeProtocol::spawn(
        &binary.to_string_lossy(),
        &ClaudeDriver::probe_args(config),
        &env,
        &scratch.cwd(),
    )?;

    let request_id = format!("initialize-{}", uuid::Uuid::new_v4());
    protocol.send(ClaudeDriver::initialize_request(&request_id))?;
    let mut legacy_init = None;
    let attempted = tokio::time::timeout(PROBE_TIMEOUT, async {
        loop {
            match protocol.next_frame().await {
                Some(ClaudeIncoming::Frame(frame)) => {
                    if is_control_response(&frame, &request_id) {
                        return Some(frame);
                    }
                    if is_system_init(&frame) {
                        legacy_init = Some(frame);
                    }
                }
                Some(ClaudeIncoming::Closed { .. }) | None => return None,
            }
        }
    })
    .await;
    let handshake = match attempted {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            if let Some(frame) = legacy_init.take() {
                frame
            } else {
                protocol.kill().await;
                return Err(ProviderError::Protocol {
                    operation: "claude_initialize".to_string(),
                    message: "Claude Code exited before the initialize handshake.".to_string(),
                    retryable: true,
                });
            }
        }
        Err(_) => {
            if let Some(frame) = legacy_init.take() {
                frame
            } else {
                protocol.kill().await;
                return Err(ProviderError::Timeout {
                    message: "Claude Code did not answer the initialize handshake in time."
                        .to_string(),
                });
            }
        }
    };

    let payload = handshake_payload(&handshake);
    let account = payload.get("account");
    let authenticated = account
        .and_then(|account| account.get("email").or_else(|| account.get("tokenSource")))
        .is_some();
    let version = payload
        .get("claude_code_version")
        .or_else(|| payload.get("version"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let models = payload
        .get("models")
        .and_then(Value::as_array)
        .map(|models| models.iter().filter_map(model_from_reported).collect())
        .unwrap_or_default();

    let usage = if include_usage {
        let request_id = format!("usage-{}", uuid::Uuid::new_v4());
        protocol.send(json!({
            "type": "control_request",
            "request_id": request_id,
            "request": { "subtype": "get_usage", "skipBehaviors": true },
        }))?;
        let account_plan = account
            .and_then(|acc| {
                acc.get("subscriptionType")
                    .or_else(|| acc.get("subscription_type"))
                    .or_else(|| acc.get("plan"))
                    .and_then(Value::as_str)
            })
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let mut snapshot = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match protocol.next_frame().await {
                    Some(ClaudeIncoming::Frame(frame)) => {
                        if frame.get("type").and_then(Value::as_str) != Some("control_response") {
                            continue;
                        }
                        let response = frame.get("response").cloned().unwrap_or(Value::Null);
                        if response.get("request_id").and_then(Value::as_str)
                            != Some(request_id.as_str())
                        {
                            continue;
                        }
                        return response.get("response").cloned();
                    }
                    Some(ClaudeIncoming::Closed { .. }) | None => return None,
                }
            }
        })
        .await
        .ok()
        .flatten()
        .and_then(|response| usage_snapshot_from_control(&response, chrono::Utc::now()));
        if let Some(usage) = snapshot.as_mut() {
            if usage.plan_label.is_none() {
                usage.plan_label = account_plan;
            }
        }
        snapshot
    } else {
        None
    };

    protocol.kill().await;
    Ok(ClaudeProbe {
        version,
        models,
        usage,
        authenticated,
    })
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
        driver: DriverKind::Claude,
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
impl ProviderAdapter for ClaudeDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::Claude
    }

    async fn capabilities(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        Ok(claude_capabilities())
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
                "Claude instance is disabled.".to_string(),
                None,
                None,
            ));
        }
        let layout = self.layout(config)?;
        let env = self.environment(config, &layout);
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
        let version = ClaudeDriver::binary_version(&binary, &env).await;
        let auth = claude_auth_hint(config, &layout, &env);
        let auth_status = match auth {
            ClaudeAuthHint::ApiKey | ClaudeAuthHint::CredentialFile => {
                ProviderAuthStatus::Authenticated
            }
            ClaudeAuthHint::Unknown => ProviderAuthStatus::Unknown,
        };

        if mode == ProbeMode::Passive {
            return Ok(ProviderStatusSnapshot {
                instance_id: config.instance_id.clone(),
                driver: DriverKind::Claude,
                display_name: config.display_name.clone(),
                enabled: true,
                installed: true,
                available: true,
                // Passive probe never handshakes or verifies credentials.
                state: ProviderHealthState::Warning,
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
                error_code: None,
                message: None,
                retryable: None,
                cooldown_until: None,
                model_verifications: Default::default(),
                last_probe_session: None,
            });
        }

        match run_probe(self, config, true).await {
            Ok(probe) => {
                if !probe.authenticated
                    && probe.models.is_empty()
                    && auth_status == ProviderAuthStatus::Unknown
                {
                    return Ok(unavailable_status(
                        config,
                        true,
                        probe.version.or(version),
                        ProviderAuthStatus::Unauthenticated,
                        ProviderHealthState::Error,
                        Some("auth_required".to_string()),
                        "Claude Code is not authenticated and advertised no models.".to_string(),
                        Some(false),
                        None,
                    ));
                }
                Ok(ProviderStatusSnapshot {
                    instance_id: config.instance_id.clone(),
                    driver: DriverKind::Claude,
                    display_name: config.display_name.clone(),
                    enabled: true,
                    installed: true,
                    available: true,
                    state: ProviderHealthState::Ready,
                    auth_status: if probe.authenticated {
                        ProviderAuthStatus::Authenticated
                    } else {
                        auth_status
                    },
                    account_identifier: config.account_identifier.clone(),
                    capabilities: declared_capabilities(
                        probe.version.as_deref().or(version.as_deref()),
                    ),
                    probed_version: probe.version.clone().or_else(|| version.clone()),
                    probed_config_fingerprint: None,
                    version: probe.version.clone().or(version),
                    models: with_default(probe.models, config.default_model.as_deref()),
                    models_retained: false,
                    usage_limits: probe.usage,
                    checked_at: chrono::Utc::now(),
                    error_code: None,
                    message: None,
                    retryable: None,
                    cooldown_until: None,
                    model_verifications: Default::default(),
                    last_probe_session: None,
                })
            }
            Err(error) => {
                let is_auth_error = matches!(error, ProviderError::AuthRequired { .. })
                    || matches!(
                        crate::primitives::classify_failure(error.to_string()),
                        ProviderError::AuthRequired { .. }
                    );
                if is_auth_error {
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
                        auth_status,
                        ProviderHealthState::Error,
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
        Ok(with_default(probe.models, config.default_model.as_deref()))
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
        let from = self.layout(&input.from_instance)?;
        let to = self.layout(&input.to_instance)?;
        if from.is_in_place_compatible_with(&to) {
            return Ok(SelectionTransitionPlan {
                strategy: SelectionTransitionStrategy::InPlace,
                reason: Some(
                    "Both instances share one CLAUDE_CONFIG_DIR, so the running process switches in place."
                        .to_string(),
                ),
            });
        }
        Ok(SelectionTransitionPlan {
            strategy: SelectionTransitionStrategy::PortableHandoff,
            reason: Some(
                "Instances use different CLAUDE_CONFIG_DIR directories; context must be handed off."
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
                message: "Claude instance is disabled.".to_string(),
            });
        }
        let layout = self.layout(&input.instance_config)?;
        materialize_claude_overlay(&layout).map_err(home_error)?;
        let binary = self.resolve_binary(&input.instance_config)?;
        let env = self.environment(&input.instance_config, &layout);
        let model = input
            .model_selection
            .as_ref()
            .map(|selection| selection.model.as_str());
        let plan_mode = input.interaction_mode == agent_contracts::provider::InteractionMode::Plan;
        let args = claude_launch_args(crate::drivers::claude::ClaudeLaunchOptions {
            config: &input.instance_config,
            model,
            resume_session: input.resume_native_thread_id.as_deref(),
            plan_mode,
            permission_mode: input.permission_mode,
            ephemeral: input.is_ephemeral(),
        });
        let protocol = ClaudeProtocol::spawn(&binary.to_string_lossy(), &args, &env, &input.cwd)?;
        let session = ClaudeSession::open(
            input.clone(),
            protocol,
            input.resume_native_thread_id.clone(),
        )
        .await?;
        Ok(Box::new(session))
    }
}

fn home_error(error: ClaudeHomeError) -> ProviderError {
    match error {
        ClaudeHomeError::Io { .. } => ProviderError::RuntimeUnavailable {
            message: error.to_string(),
        },
        _ => ProviderError::Validation {
            message: error.to_string(),
        },
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
