//! First-party Antigravity [`ProviderAdapter`].
//!
//! The adapter owns account isolation, credential lifecycle, model discovery, quota reading, and
//! the ACP flavor. It never touches SQLite and never starts a process during a passive probe.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use agent_contracts::{
    DriverKind, ModelDescriptor, OpenSessionRequest, ProbeMode, ProviderAdapter,
    ProviderAuthStatus, ProviderCapabilities, ProviderError, ProviderHealthState,
    ProviderInstanceConfig, ProviderSession, ProviderStatusSnapshot, UsageLimitsSnapshot,
    UsageReadPermit,
};
use async_trait::async_trait;
use chrono::Utc;

use super::{
    acp_flavor::{capabilities_for_version, client_info, models_from_session, runtime_modes},
    auth::{
        guard_native_prompt, sign_out_instance, AntigravityAuthController,
        AntigravityCommandOrigin, AntigravityLifecycleOutcome,
    },
    config::AntigravityAuthConfig,
    ephemeral_sandbox::{DisposableAntigravitySandbox, SandboxedAntigravitySession},
    installation::{AntigravityExecutable, AntigravityInstallation, AntigravityRuntimeLease},
    platform::AntigravityPlatform,
    profile::{has_saved_sign_in, prepare_profile, AntigravityProfile},
    session::{
        AntigravityHandshake, AntigravityNewSessionRequest, AntigravitySession,
        AntigravitySessionOptions, AntigravityTransport,
    },
    spawn::{build_launch_plan, AntigravityLaunchInput, AntigravityLaunchPlan},
    storage::{resolve_instance_directories, AntigravityInstanceDirectories},
    usage::AntigravityUsageReader,
};

/// Independent short deadline for the probe teardown `session/delete`.
///
/// A wedged agent must never hold a probe open: failure only warns, because the probe result
/// itself is already complete.
const SESSION_DELETE_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(2_500);

/// Result of one two-phase active probe.
struct AntigravityProbeOutcome {
    models: Vec<ModelDescriptor>,
    handshake: AntigravityHandshake,
    receipt: agent_contracts::ProbeSessionReceipt,
}

/// Creates the ACP transport for one fully prepared Antigravity process.
pub trait AntigravityTransportFactory: Send + Sync {
    /// Spawns or reuses a transport for `plan`.
    fn spawn(
        &self,
        plan: &AntigravityLaunchPlan,
    ) -> Result<Arc<dyn AntigravityTransport>, ProviderError>;
}

struct PreparedInstance {
    profile: AntigravityProfile,
    executable: AntigravityExecutable,
    lease: AntigravityRuntimeLease,
    plan: AntigravityLaunchPlan,
}

/// Multi-account Antigravity adapter.
pub struct AntigravityDriver {
    state_dir: PathBuf,
    /// `@local-data/provider-accounts/antigravity`; an overlay profile lives at
    /// `accounts_root/<instance_id>`.
    accounts_root: PathBuf,
    /// The host's `~/.gemini`. Injectable so a sandbox never projects the developer's real home.
    native_home: PathBuf,
    installation: AntigravityInstallation,
    transport_factory: Arc<dyn AntigravityTransportFactory>,
    usage_reader: Option<AntigravityUsageReader>,
    platform: AntigravityPlatform,
    environment: BTreeMap<String, String>,
    auth_controller: Arc<AntigravityAuthController>,
}

impl std::fmt::Debug for AntigravityDriver {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AntigravityDriver")
            .field("state_dir", &self.state_dir)
            .field("managed_root", &self.installation.managed_root())
            .field("platform", &self.platform)
            .field("has_usage_reader", &self.usage_reader.is_some())
            .finish_non_exhaustive()
    }
}

fn validation(message: impl Into<String>) -> ProviderError {
    ProviderError::Validation {
        message: message.into(),
    }
}

fn expand_home_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    }
    PathBuf::from(raw)
}

fn executable_override(config: &ProviderInstanceConfig) -> Option<PathBuf> {
    config
        .binary_override_path
        .as_ref()
        .map(|path| expand_home_path(path.as_str()))
        .filter(|path| !path.as_os_str().is_empty())
}

/// Resolves the layout one session runs under.
///
/// The request's `storage_layout` is authoritative. An earlier revision treated the *default*
/// variant as an "unspecified" sentinel and fell back to `instance_config.storage_layout`; that
/// worked only while the default was a value no caller ever asked for explicitly. Now that the
/// default is a real layout a caller may genuinely request, a sentinel would silently downgrade
/// an explicit request to whatever the persisted row happens to say. The single production
/// caller (`agent_providers::execution_bridge`) always fills the field from the resolved
/// effective instance config, so nothing is lost.
fn effective_storage_layout(input: &OpenSessionRequest) -> agent_contracts::StorageLayout {
    input.storage_layout
}

impl AntigravityDriver {
    /// Creates an adapter over a control-plane state directory.
    pub fn new(
        state_dir: impl Into<PathBuf>,
        accounts_root: impl Into<PathBuf>,
        installation: AntigravityInstallation,
        transport_factory: Arc<dyn AntigravityTransportFactory>,
    ) -> Self {
        Self {
            state_dir: state_dir.into(),
            accounts_root: accounts_root.into(),
            native_home: super::storage::native_gemini_home()
                .unwrap_or_else(|_| PathBuf::from(".gemini")),
            installation,
            transport_factory,
            usage_reader: None,
            platform: AntigravityPlatform::current(),
            environment: std::env::vars().collect(),
            auth_controller: Arc::new(AntigravityAuthController::new()),
        }
    }

    /// Overrides the native `~/.gemini` an overlay projects from (sandboxes and tests).
    pub fn with_native_home(mut self, native_home: impl Into<PathBuf>) -> Self {
        self.native_home = native_home.into();
        self
    }

    /// Attaches a usage reader backed by a network transport implemented outside the engine.
    pub fn with_usage_reader(mut self, reader: AntigravityUsageReader) -> Self {
        self.usage_reader = Some(reader);
        self
    }

    /// Overrides the detected host platform (used by cross-platform tests).
    pub fn with_platform(mut self, platform: AntigravityPlatform) -> Self {
        self.platform = platform;
        self
    }

    /// Overrides the inherited process environment used for executable lookup and launches.
    pub fn with_environment(mut self, environment: BTreeMap<String, String>) -> Self {
        self.environment = environment;
        self
    }

    /// Shares a sign-in controller with the control plane.
    pub fn with_auth_controller(mut self, controller: Arc<AntigravityAuthController>) -> Self {
        self.auth_controller = controller;
        self
    }

    /// Returns the sign-in controller for this adapter.
    pub fn auth_controller(&self) -> &Arc<AntigravityAuthController> {
        &self.auth_controller
    }

    /// Returns the control-plane state directory.
    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Resolves the isolated directories for an instance without creating them.
    pub fn instance_directories(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<AntigravityInstanceDirectories, ProviderError> {
        resolve_instance_directories(
            &self.state_dir,
            &self.accounts_root,
            &self.native_home,
            &config.instance_id,
            config.storage_layout,
        )
    }

    /// Rejects a non-human `/logout` prompt before it reaches Antigravity.
    pub fn guard_prompt(
        &self,
        origin: AntigravityCommandOrigin,
        text: &str,
        has_attachments: bool,
    ) -> Result<(), ProviderError> {
        guard_native_prompt(origin, text, has_attachments)
    }

    /// Stops every session while preserving the saved Google sign-in.
    pub fn disable(&self, stop_sessions: impl FnOnce() -> usize) -> AntigravityLifecycleOutcome {
        super::auth::disable_instance(stop_sessions)
    }

    /// Stops every session and deletes only the saved sign-in files.
    ///
    /// Conversation databases and project files stay untouched.
    pub fn sign_out(
        &self,
        config: &ProviderInstanceConfig,
        stop_sessions: impl FnOnce() -> usize,
    ) -> Result<AntigravityLifecycleOutcome, ProviderError> {
        let directories = self.instance_directories(config)?;
        let profile = AntigravityProfile::from_directories(&directories);
        sign_out_instance(&profile, stop_sessions)
    }

    /// Prepares the profile, executable, and launch plan for one instance.
    fn prepare(
        &self,
        config: &ProviderInstanceConfig,
        layout: agent_contracts::StorageLayout,
        cwd: Option<&Path>,
        write_profile: bool,
    ) -> Result<PreparedInstance, ProviderError> {
        if config.driver != DriverKind::Antigravity {
            return Err(validation(format!(
                "Instance '{}' is not an Antigravity instance.",
                config.instance_id
            )));
        }
        let auth = AntigravityAuthConfig::from_instance_config(config)?;
        if let Some(issue) = auth.config_issue() {
            return Err(validation(issue));
        }
        let directories = resolve_instance_directories(
            &self.state_dir,
            &self.accounts_root,
            &self.native_home,
            &config.instance_id,
            layout,
        )?;
        // A native-primary profile *is* the developer's real Gemini home. Creating its
        // directories, chmod-ing them or rewriting `settings.json` would mutate the host's own
        // Antigravity install, so only a genuinely isolated profile is prepared.
        let isolated = layout == agent_contracts::StorageLayout::AuthOverlay;
        let profile = if write_profile && isolated {
            prepare_profile(&directories, &auth, self.platform)?
        } else {
            AntigravityProfile::from_directories(&directories)
        };
        let override_path = executable_override(config);
        let (executable, lease) = self.installation.acquire(
            override_path.as_deref(),
            &self.environment,
            self.platform,
        )?;
        let launch_cwd = cwd.unwrap_or(profile.gemini_home.as_path());
        let plan = build_launch_plan(AntigravityLaunchInput {
            executable: &executable.executable_path,
            profile: &profile,
            cwd: launch_cwd,
            base_env: &self.environment,
            auth: &auth,
            platform: self.platform,
            runtime_temp_directory: None,
            extra_args: &config.launch_args,
            env_overrides: &config.env_overrides,
            native_profile: layout == agent_contracts::StorageLayout::NativePrimary,
        })?;
        Ok(PreparedInstance {
            profile,
            executable,
            lease,
            plan,
        })
    }

    /// Prepares a launch plan backed by an atomic disposable `GEMINI_HOME` sandbox so probes and
    /// ephemeral turns never persist sessions into the user's real Gemini directory.
    fn prepare_disposable(
        &self,
        config: &ProviderInstanceConfig,
        layout: agent_contracts::StorageLayout,
        cwd: Option<&Path>,
    ) -> Result<(PreparedInstance, DisposableAntigravitySandbox), ProviderError> {
        if config.driver != DriverKind::Antigravity {
            return Err(validation(format!(
                "Instance '{}' is not an Antigravity instance.",
                config.instance_id
            )));
        }
        let auth = AntigravityAuthConfig::from_instance_config(config)?;
        if let Some(issue) = auth.config_issue() {
            return Err(validation(issue));
        }
        let directories = resolve_instance_directories(
            &self.state_dir,
            &self.accounts_root,
            &self.native_home,
            &config.instance_id,
            layout,
        )?;
        let isolated = layout == agent_contracts::StorageLayout::AuthOverlay;
        let real_profile = if isolated {
            prepare_profile(&directories, &auth, self.platform)?
        } else {
            AntigravityProfile::from_directories(&directories)
        };
        let sandbox = DisposableAntigravitySandbox::prepare(&real_profile, &auth, isolated)?;
        let sandbox_profile = sandbox.profile();
        let override_path = executable_override(config);
        let (executable, lease) = self.installation.acquire(
            override_path.as_deref(),
            &self.environment,
            self.platform,
        )?;
        let launch_cwd = cwd.unwrap_or(sandbox_profile.gemini_home.as_path());
        let plan = build_launch_plan(AntigravityLaunchInput {
            executable: &executable.executable_path,
            profile: &sandbox_profile,
            cwd: launch_cwd,
            base_env: &self.environment,
            auth: &auth,
            platform: self.platform,
            runtime_temp_directory: None,
            extra_args: &config.launch_args,
            env_overrides: &config.env_overrides,
            native_profile: layout == agent_contracts::StorageLayout::NativePrimary,
        })?;
        Ok((
            PreparedInstance {
                profile: sandbox_profile,
                executable,
                lease,
                plan,
            },
            sandbox,
        ))
    }

    fn runtime_version(&self, config: &ProviderInstanceConfig) -> Option<String> {
        self.installation
            .resolve(
                executable_override(config).as_deref(),
                &self.environment,
                self.platform,
            )
            .ok()
            .and_then(|executable| executable.version)
    }

    fn capabilities_for(
        &self,
        auth: &AntigravityAuthConfig,
        version: Option<&str>,
    ) -> ProviderCapabilities {
        capabilities_for_version(auth.auth_method.supports_usage_query(), version)
    }

    /// Fills the capability snapshot from a real `initialize` handshake.
    ///
    /// Every session-lifecycle and multimodal field comes from what the agent advertised.
    /// Only the driver's own client-side facts — which the handshake cannot speak to — are
    /// layered on top, so a static default can never overwrite handshake truth.
    fn capabilities_from_handshake(
        &self,
        auth: &AntigravityAuthConfig,
        negotiated: &agent_client_protocol::schema::v1::AgentCapabilities,
    ) -> ProviderCapabilities {
        let mut capabilities = crate::acp::capabilities_from_handshake(negotiated);
        capabilities.supports_native_subagents = true;
        capabilities.subagents_read_only = true;
        capabilities.supports_usage_query = auth.auth_method.supports_usage_query();
        capabilities.native_permission_enforcement = true;
        capabilities.supported_permission_modes = runtime_modes(false);
        // Antigravity itself offers no plan mode, no elicitation and no background-work
        // reporting; the generic ACP projection would otherwise claim the protocol maximum.
        capabilities.supports_plan_mode = false;
        capabilities.emits_proposed_plan = false;
        capabilities.supports_structured_questions = false;
        capabilities.supports_background_work_wait = false;
        // `supports_text_generation` is deliberately **not** overridden here: it is a
        // client-side protocol guarantee of any conformant ACP agent (the generic projection
        // owns it), and pinning it off would keep an upgraded Antigravity permanently locked
        // out of the stateless one-shot businesses even after it declares `session/delete`.
        capabilities
    }

    /// Runs the two-phase active probe in a canonicalized throw-away workspace.
    ///
    /// Phase 1 is a bare `initialize` (zero session side effects); phase 2 creates one session
    /// with explicitly empty `mcpServers` to read the model catalog. Teardown deletes that
    /// session when the handshake declared `sessionCapabilities.delete`, waits for the child to
    /// exit, and only then reclaims the scratch directory.
    async fn run_active_probe(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<AntigravityProbeOutcome, ProviderError> {
        let scratch = crate::sandbox::ProbeScratchDir::create(&crate::sandbox::app_cache_root());
        let cwd = crate::primitives::canonicalize_workspace(scratch.path())?;
        let (prepared, sandbox) =
            self.prepare_disposable(config, config.storage_layout, Some(&cwd))?;
        let transport = self.transport_factory.spawn(&prepared.plan)?;
        let handshake = transport
            .initialize(client_info(prepared.executable.version.as_deref()))
            .await?;
        let native = transport
            .new_session(AntigravityNewSessionRequest {
                // The probe session itself must live in the canonicalized throw-away
                // directory, not in the account's real Gemini home: a probe must not leave
                // anything behind in the user's own profile.
                cwd: cwd.clone(),
                extra_roots: Vec::new(),
                mcp_servers: Vec::new(),
            })
            .await?;
        let models = models_from_session(&native.config_options, &BTreeMap::new());
        let native_session_id = native.session_id.clone();
        if let Err(error) = transport.close_session(&native.session_id).await {
            tracing::warn!(
                action = "antigravity.probe.session_close_warning",
                error = %error,
                "the probe session could not be closed cleanly"
            );
        }
        let mut session_deleted = false;
        if handshake
            .agent_capabilities
            .session_capabilities
            .delete
            .is_some()
        {
            match transport
                .delete_session(&native.session_id, SESSION_DELETE_TIMEOUT)
                .await
            {
                Ok(deleted) => {
                    session_deleted = deleted;
                }
                Err(error) => {
                    tracing::warn!(
                        action = "antigravity.probe.session_delete_warning",
                        error = %error,
                        "the probe session could not be deleted from the agent's history"
                    );
                }
            }
        }
        transport.shutdown().await;
        sandbox.sync_refreshed_credentials();
        drop(prepared.lease);
        drop(sandbox);
        drop(scratch);
        let receipt = agent_contracts::ProbeSessionReceipt {
            driver: DriverKind::Antigravity,
            instance_id: config.instance_id.clone(),
            native_session_id,
            origin: "active_probe".to_string(),
            execution_purpose: None,
            session_deleted,
            created_at: Utc::now(),
        };
        Ok(AntigravityProbeOutcome {
            models,
            handshake,
            receipt,
        })
    }
}

#[async_trait]
impl ProviderAdapter for AntigravityDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::Antigravity
    }

    async fn capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        let auth = AntigravityAuthConfig::from_instance_config(config)?;
        Ok(self.capabilities_for(&auth, self.runtime_version(config).as_deref()))
    }

    async fn probe_capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<agent_contracts::CapabilityProbe, ProviderError> {
        let auth = AntigravityAuthConfig::from_instance_config(config)?;
        let scratch = crate::sandbox::ProbeScratchDir::create(&crate::sandbox::app_cache_root());
        let cwd = crate::primitives::canonicalize_workspace(scratch.path())?;
        let (prepared, sandbox) =
            self.prepare_disposable(config, config.storage_layout, Some(&cwd))?;
        let transport = self.transport_factory.spawn(&prepared.plan)?;
        // Phase 1 only: a bare `initialize`. No session is created, so nothing is written into
        // the agent's own history.
        let handshake = transport
            .initialize(client_info(prepared.executable.version.as_deref()))
            .await;
        transport.shutdown().await;
        sandbox.sync_refreshed_credentials();
        drop(prepared.lease);
        drop(sandbox);
        drop(scratch);
        let handshake = handshake?;
        Ok(agent_contracts::CapabilityProbe {
            capabilities: self.capabilities_from_handshake(&auth, &handshake.agent_capabilities),
            probed_version: handshake
                .agent_version
                .or_else(|| prepared.executable.version.clone()),
            auth_method: handshake.auth_method,
        })
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        if config.driver != DriverKind::Antigravity {
            return Err(validation(format!(
                "Instance '{}' is not an Antigravity instance.",
                config.instance_id
            )));
        }
        let auth = AntigravityAuthConfig::from_instance_config(config)?;
        let directories = resolve_instance_directories(
            &self.state_dir,
            &self.accounts_root,
            &self.native_home,
            &config.instance_id,
            config.storage_layout,
        )?;
        let profile = AntigravityProfile::from_directories(&directories);
        let environment = &self.environment;
        let executable = self.installation.resolve(
            executable_override(config).as_deref(),
            environment,
            self.platform,
        );
        let (installed, version, installation_message) = match executable {
            Ok(executable) => (true, executable.version, None),
            Err(error) => (false, None, Some(error.to_string())),
        };
        let config_issue = auth.config_issue();
        let signed_in = if auth.auth_method.uses_api_key() {
            config_issue.is_none()
        } else {
            has_saved_sign_in(&profile)
        };
        let auth_status = if signed_in {
            ProviderAuthStatus::Authenticated
        } else {
            ProviderAuthStatus::Unauthenticated
        };
        // Passive: nothing has shaken hands, so the snapshot stays all-false + unprobed
        // instead of publishing the version-table declaration as if it were observed truth.
        let capabilities = ProviderCapabilities::default();
        let (state, error_code, mut message) = if !config.enabled {
            (ProviderHealthState::Disabled, None, None)
        } else if !installed {
            (
                ProviderHealthState::Error,
                Some("runtime_unavailable".to_string()),
                installation_message,
            )
        } else if let Some(issue) = config_issue {
            (
                ProviderHealthState::Warning,
                Some("config_invalid".to_string()),
                Some(issue),
            )
        } else if !signed_in {
            (
                ProviderHealthState::Warning,
                Some("auth_required".to_string()),
                Some("Sign in with Google to use Antigravity.".to_string()),
            )
        } else {
            // Passive probe never performs a live handshake, so presence of a local token file
            // is unverified (`Warning`) rather than proven `Ready`.
            (ProviderHealthState::Warning, None, None)
        };
        if !installed && message.is_none() {
            message = Some("The Antigravity runtime is not installed.".to_string());
        }
        let mut snapshot = ProviderStatusSnapshot {
            instance_id: config.instance_id.clone(),
            driver: DriverKind::Antigravity,
            display_name: config.display_name.clone(),
            enabled: config.enabled,
            installed,
            available: config.enabled && installed,
            state,
            auth_status,
            account_identifier: config.account_identifier.clone(),
            version,
            probed_version: None,
            probed_config_fingerprint: None,
            capabilities,
            models: Vec::new(),
            models_retained: false,
            usage_limits: None,
            checked_at: Utc::now(),
            error_code,
            message,
            retryable: None,
            cooldown_until: None,
            model_verifications: Default::default(),
            last_probe_session: None,
        };
        if mode == ProbeMode::ActiveRefresh && snapshot.installed && config.enabled {
            // Antigravity exposes no health endpoint: the honest active answer is a real
            // `agy acp` handshake in a throw-away workspace, which also yields the models.
            match self.run_active_probe(config).await {
                // A handshake that reports no models proves the runtime started but not that
                // it can serve a turn: the account/plan behind this profile cannot be sent a
                // model, so the instance is not ready. Passive probes stay untouched.
                Ok(outcome) if outcome.models.is_empty() => {
                    snapshot.last_probe_session = Some(outcome.receipt);
                    snapshot.models.clear();
                    snapshot.models_retained = false;
                    snapshot.capabilities.probe_state =
                        agent_contracts::CapabilityProbeState::Unprobed;
                    snapshot.state = ProviderHealthState::Error;
                    snapshot.available = false;
                    snapshot.error_code = Some("model_catalog_empty".to_string());
                    snapshot.retryable = Some(true);
                    snapshot.cooldown_until = None;
                    snapshot.message = Some(
                        "The Antigravity ACP handshake completed but advertised no models. \
                         This may be caused by a transient network/TLS timeout, an expired login, \
                         or the account plan."
                            .to_string(),
                    );
                }
                Ok(outcome) => {
                    snapshot.last_probe_session = Some(outcome.receipt);
                    snapshot.models = outcome.models;
                    snapshot.models_retained = false;
                    snapshot.auth_status = ProviderAuthStatus::Authenticated;
                    snapshot.capabilities = self
                        .capabilities_from_handshake(&auth, &outcome.handshake.agent_capabilities);
                    snapshot.probed_version = outcome
                        .handshake
                        .agent_version
                        .or_else(|| snapshot.version.clone());
                    snapshot.state = ProviderHealthState::Ready;
                    snapshot.available = true;
                    snapshot.error_code = None;
                    snapshot.message = None;
                    snapshot.retryable = None;
                    snapshot.cooldown_until = None;
                }
                Err(error) => {
                    let is_auth_error = matches!(error, ProviderError::AuthRequired { .. })
                        || matches!(
                            crate::primitives::classify_failure(error.to_string()),
                            ProviderError::AuthRequired { .. }
                        );
                    snapshot.models.clear();
                    snapshot.models_retained = false;
                    snapshot.capabilities.probe_state =
                        agent_contracts::CapabilityProbeState::Unprobed;
                    if is_auth_error {
                        snapshot.auth_status = ProviderAuthStatus::Unauthenticated;
                        snapshot.error_code = Some("auth_required".to_string());
                        snapshot.retryable = Some(false);
                        snapshot.cooldown_until = None;
                    } else {
                        snapshot.error_code = Some(error.error_code().to_string());
                        snapshot.retryable = Some(error.is_retryable());
                        snapshot.cooldown_until = error.resets_at();
                    }
                    snapshot.state = ProviderHealthState::Error;
                    snapshot.available = false;
                    snapshot.message = Some(error.to_string());
                }
            }
            snapshot.checked_at = Utc::now();
        }
        Ok(snapshot)
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        Ok(self.run_active_probe(config).await?.models)
    }

    async fn read_usage_limits(
        &self,
        config: &ProviderInstanceConfig,
        _permit: UsageReadPermit,
    ) -> Result<Option<UsageLimitsSnapshot>, ProviderError> {
        let Some(reader) = self.usage_reader.as_ref() else {
            return Ok(None);
        };
        let auth = AntigravityAuthConfig::from_instance_config(config)?;
        let directories = resolve_instance_directories(
            &self.state_dir,
            &self.accounts_root,
            &self.native_home,
            &config.instance_id,
            config.storage_layout,
        )?;
        let profile = AntigravityProfile::from_directories(&directories);
        Ok(Some(
            reader.read(&profile, auth.auth_method, Utc::now()).await,
        ))
    }

    async fn open_session(
        &self,
        input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        if input.cwd.trim().is_empty() {
            return Err(validation(
                "An Antigravity session needs a workspace directory.",
            ));
        }
        let layout = effective_storage_layout(&input);
        let ephemeral = input.is_ephemeral();
        let (prepared, disposable_sandbox) = if ephemeral {
            let (prepared, sandbox) = self.prepare_disposable(
                &input.instance_config,
                layout,
                Some(Path::new(&input.cwd)),
            )?;
            (prepared, Some(sandbox))
        } else {
            (
                self.prepare(
                    &input.instance_config,
                    layout,
                    Some(Path::new(&input.cwd)),
                    true,
                )?,
                None,
            )
        };
        let transport = self.transport_factory.spawn(&prepared.plan)?;
        transport
            .initialize(client_info(prepared.executable.version.as_deref()))
            .await?;
        let auth = AntigravityAuthConfig::from_instance_config(&input.instance_config)?;
        let capabilities = capabilities_for_version(
            auth.auth_method.supports_usage_query(),
            prepared.executable.version.as_deref(),
        );
        let session = AntigravitySession::new(
            AntigravitySessionOptions {
                instance_id: input.instance_config.instance_id.clone(),
                provider_session_id: input.provider_session_id.clone(),
                capabilities,
                runtime_version: prepared.executable.version.clone(),
                cwd: PathBuf::from(&input.cwd),
                extra_roots: input.extra_roots.iter().map(PathBuf::from).collect(),
                profile_root: prepared.profile.gemini_home.clone(),
                default_model: input.instance_config.default_model.clone(),
            },
            transport,
            Some(prepared.lease),
        );
        if let Some(sandbox) = disposable_sandbox {
            Ok(Box::new(SandboxedAntigravitySession::new(
                Box::new(session),
                sandbox,
            )))
        } else {
            Ok(Box::new(session))
        }
    }
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "usage_guard_tests.rs"]
mod usage_guard_tests;
