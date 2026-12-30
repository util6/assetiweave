//! Strict generic ACP driver: any ACP-compliant agent, zero vendor branching.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    NewSessionResponse, SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOption, SessionConfigSelectOptions, SessionId,
};
use agent_contracts::{
    plan_permission_relock, CapabilityProbe, DriverKind, ModelDescriptor, OpenSessionRequest,
    PermissionLockOption, PermissionMode, PermissionRelock, ProbeMode, ProviderAdapter,
    ProviderCapabilities, ProviderError, ProviderHealthState, ProviderInstanceConfig,
    ProviderOptionDescriptor, ProviderSession, ProviderSessionId, ProviderStatusSnapshot,
    StorageLayout, ThreadId,
};
use async_trait::async_trait;

use super::config::{parse_instance_config_for, resolve_launch, GenericAcpConfig};
use super::registry::{AcpRegistry, LaunchSpec};
use super::session::GenericAcpSession;
use crate::acp::events::convert_config_option;
use crate::acp::{
    AcpClientOptions, AcpRuntimeOptions, AcpSessionRuntime, AcpSpawnSpec, SharedAcpFlavorHook,
    ToolPolicy,
};
use crate::primitives::{canonicalize_workspace, passive_status, AdapterRuntime};
use crate::sandbox::{
    app_cache_root, build_child_environment, plan_layout, sandbox_layout_for, ProbeScratchDir,
    SandboxLayout, SandboxPlan,
};

/// Opens an [`AcpSessionRuntime`] for a freshly resolved launch spec.
///
/// Production spawns a real child process. Tests inject a recorded JSON-RPC frame stream at the
/// same line-transport boundary the real process uses, so discovery can be exercised without a
/// live agent and without touching private internals.
#[async_trait]
trait GenericAcpRuntimeConnector: Send + Sync {
    /// Connects to an ACP agent by spawning a process or replaying recorded frames.
    ///
    /// `flavor` is the driver's optional dialect hook. It rides along the connector so the active
    /// discovery handshake negotiates through exactly the same seams as a real session instead of
    /// bypassing the hook. Vendor-neutral connectors ignore it.
    async fn connect(
        &self,
        options: AcpRuntimeOptions,
        spawn: AcpSpawnSpec,
        flavor: Option<SharedAcpFlavorHook>,
    ) -> Result<AcpSessionRuntime, ProviderError>;
}

/// Last-mile environment policy owned by a first-class wrapper driver.
///
/// The generic ACP driver knows nothing about a vendor's credential variables or directory
/// variables. A first-class wrapper driver supplies this hook so it can inject its own variables
/// and **explicitly strip** the ones it refuses to inherit, without teaching the generic driver
/// about any vendor.
pub trait DriverEnvironmentPolicy: Send + Sync {
    /// Mutates the fully built child environment in place.
    fn apply(&self, env: &mut BTreeMap<String, String>, config: &ProviderInstanceConfig);
}

/// Production connector that spawns the resolved ACP child process.
#[derive(Debug, Default)]
struct SpawnProcessConnector;

#[async_trait]
impl GenericAcpRuntimeConnector for SpawnProcessConnector {
    async fn connect(
        &self,
        options: AcpRuntimeOptions,
        spawn: AcpSpawnSpec,
        flavor: Option<SharedAcpFlavorHook>,
    ) -> Result<AcpSessionRuntime, ProviderError> {
        AcpSessionRuntime::spawn_process_with_hook(options, spawn, flavor).await
    }
}

/// Generic ACP driver serving registry agents and user-provided local ACP commands.
pub struct GenericAcpDriver {
    app_data_root: PathBuf,
    registry: Arc<AcpRegistry>,
    packer: Arc<dyn agent_contracts::PromptPacker>,
    flavor_hook: Option<SharedAcpFlavorHook>,
    connector: Arc<dyn GenericAcpRuntimeConnector>,
    /// Sandbox state a first-class wrapper driver pins for every instance it owns.
    ///
    /// `None` keeps the neutral behaviour: the persisted `StorageLayout` decides.
    sandbox_layout: Option<SandboxLayout>,
    /// Native configuration root handed to [`SandboxLayout::IsolatedData`] plans.
    native_config_dir: Option<PathBuf>,
    /// Vendor environment policy applied last, after the sandbox plan and launch spec.
    env_policy: Option<Arc<dyn DriverEnvironmentPolicy>>,
    /// Driver kinds a first-class wrapper owns and delegates to this protocol implementation.
    ///
    /// Kept as caller-supplied data so the generic core stays vendor-neutral.
    extra_driver_kinds: Vec<DriverKind>,
}

impl GenericAcpDriver {
    /// Builds a driver with the built-in registry and the T3-compatible prompt packer.
    pub fn new(app_data_root: impl Into<PathBuf>) -> Self {
        Self {
            app_data_root: app_data_root.into(),
            registry: Arc::new(AcpRegistry::builtin()),
            packer: Arc::new(agent_contracts::StandardPromptPacker),
            flavor_hook: None,
            connector: Arc::new(SpawnProcessConnector),
            sandbox_layout: None,
            native_config_dir: None,
            env_policy: None,
            extra_driver_kinds: Vec::new(),
        }
    }

    /// Pins the sandbox state used for every instance this driver opens.
    ///
    /// This is the seam a first-class wrapper driver uses to impose its own directory policy
    /// without duplicating the ACP protocol implementation.
    pub fn with_sandbox_layout(
        mut self,
        layout: SandboxLayout,
        native_config_dir: Option<PathBuf>,
    ) -> Self {
        self.sandbox_layout = Some(layout);
        self.native_config_dir = native_config_dir;
        self
    }

    /// Registers a driver kind a first-class wrapper owns and delegates to this driver.
    pub fn with_driver_kind(mut self, kind: DriverKind) -> Self {
        self.extra_driver_kinds.push(kind);
        self
    }

    /// Attaches a vendor environment policy applied to every child environment this driver builds.
    pub fn with_environment_policy(mut self, policy: Arc<dyn DriverEnvironmentPolicy>) -> Self {
        self.env_policy = Some(policy);
        self
    }

    /// Injects an optional dialect hook (default: none, vendor-neutral behavior).
    pub fn with_flavor_hook(mut self, hook: Option<SharedAcpFlavorHook>) -> Self {
        self.flavor_hook = hook;
        self
    }

    /// Replaces the curated registry (for example with a freshly downloaded snapshot).
    pub fn with_registry(mut self, registry: AcpRegistry) -> Self {
        self.registry = Arc::new(registry);
        self
    }

    /// Replaces the prompt packer.
    pub fn with_packer(mut self, packer: Arc<dyn agent_contracts::PromptPacker>) -> Self {
        self.packer = packer;
        self
    }

    /// Replaces the ACP runtime connector (tests inject a recorded frame stream).
    #[cfg(test)]
    fn with_connector(mut self, connector: Arc<dyn GenericAcpRuntimeConnector>) -> Self {
        self.connector = connector;
        self
    }

    /// Returns the registry used to resolve `driver_config.agent`.
    pub fn registry(&self) -> &AcpRegistry {
        &self.registry
    }

    fn app_data_root(&self) -> &Path {
        &self.app_data_root
    }
}

/// `clientInfo.name` a stateless internal one-shot task identifies itself with.
///
/// An agent may legitimately treat an unattended internal task differently from an interactive
/// editor session, and a distinct identity is what lets it tell the two apart without the
/// driver guessing at vendor-specific behaviour.
pub const INTERNAL_TASK_CLIENT_NAME: &str = "assetiweave-internal-task";

/// Deadline for waiting for the probe child process to exit before reclaiming its workspace.
const PROCESS_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Result of one two-phase active probe.
struct ActiveProbeOutcome {
    models: Result<Vec<ModelDescriptor>, ProviderError>,
    handshake: CapabilityProbe,
    receipt: agent_contracts::ProbeSessionReceipt,
}

/// Independent short deadline for the discovery teardown `session/delete`.
///
/// A wedged agent must never hold a probe open: failure only warns, because the model catalog
/// has already been read.
const SESSION_DELETE_TIMEOUT: Duration = Duration::from_millis(2_500);

/// Honest declarative capabilities of any ACP-compliant agent.
///
/// This is the **pre-handshake** declaration only. It may never be the source of an active
/// probe's capability snapshot: [`crate::acp::capabilities_from_handshake`] is the sole
/// authority there, so an agent that does not declare `sessionCapabilities.delete` is never
/// reported as supporting traceless execution.
pub fn generic_capabilities() -> ProviderCapabilities {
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
        supports_interrupt: true,
        supports_plan_mode: true,
        emits_proposed_plan: true,
        supports_mcp_tools: true,
        supports_background_work_wait: true,
        supported_permission_modes: vec![PermissionMode::Supervised],
        ..ProviderCapabilities::default()
    }
}

#[async_trait]
impl ProviderAdapter for GenericAcpDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::GenericAcp
    }

    async fn capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        parse_instance_config_for(config, &self.extra_driver_kinds)?;
        Ok(generic_capabilities())
    }

    async fn probe_capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<CapabilityProbe, ProviderError> {
        let parsed = parse_instance_config_for(config, &self.extra_driver_kinds)?;
        let plan = self.plan(config);
        plan.prepare()
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!(
                    "cannot prepare ACP sandbox at {}: {error}",
                    plan.root().display()
                ),
            })?;
        // A bare `initialize` in a throw-away workspace: no session is created, so nothing is
        // written into the agent's own history.
        let scratch = ProbeScratchDir::create(&app_cache_root());
        let outcome = self
            .run_handshake(config, &parsed, &plan, scratch.path())
            .await;
        drop(scratch);
        outcome
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        let parsed = parse_instance_config_for(config, &self.extra_driver_kinds)?;
        let plan = self.plan(config);
        let launch = resolve_launch(config, &parsed, &self.registry, &plan)?;
        // A passive probe must not hand out the pre-handshake declaration: every optional
        // capability stays false until a real `initialize` confirms it.
        let mut snapshot =
            passive_status(config, &ProviderCapabilities::default(), &launch.program);
        if mode == ProbeMode::Passive {
            return Ok(snapshot);
        }
        // An ACP agent has no separate health endpoint: the only honest "active" answer is a
        // real handshake. Discovery spawns the agent in a throw-away workspace, so this both
        // proves the launch vector works and returns the dynamic model catalog.
        match self.run_active_probe(config).await {
            Ok(outcome) => {
                snapshot.last_probe_session = Some(outcome.receipt);
                // Handshake truth replaces the static placeholder; the static default must
                // never survive an active probe.
                snapshot.capabilities = outcome.handshake.capabilities;
                snapshot.probed_version = outcome
                    .handshake
                    .probed_version
                    .or_else(|| snapshot.version.clone());
                match outcome.models {
                    Ok(models) => {
                        snapshot.models = models;
                        snapshot.auth_status = agent_contracts::ProviderAuthStatus::Authenticated;
                        snapshot.models_retained = false;
                        snapshot.state = ProviderHealthState::Ready;
                        snapshot.available = true;
                        snapshot.error_code = None;
                        snapshot.message = None;
                        snapshot.retryable = None;
                        snapshot.cooldown_until = None;
                    }
                    Err(error) => {
                        snapshot.models.clear();
                        snapshot.models_retained = false;
                        snapshot.capabilities.probe_state =
                            agent_contracts::CapabilityProbeState::Unprobed;
                        snapshot.error_code = Some(error.error_code().to_string());
                        snapshot.retryable = Some(error.is_retryable());
                        snapshot.cooldown_until = error.resets_at();
                        snapshot.state = ProviderHealthState::Error;
                        snapshot.available = false;
                        snapshot.message = Some(error.to_string());
                    }
                }
            }
            Err(error) => {
                snapshot.models.clear();
                snapshot.models_retained = false;
                snapshot.capabilities.probe_state = agent_contracts::CapabilityProbeState::Unprobed;
                let is_auth_error = matches!(error, ProviderError::AuthRequired { .. })
                    || matches!(
                        crate::primitives::classify_failure(error.to_string()),
                        ProviderError::AuthRequired { .. }
                    );
                if is_auth_error {
                    snapshot.auth_status = agent_contracts::ProviderAuthStatus::Unauthenticated;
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
        Ok(snapshot)
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        self.run_active_probe(config).await?.models
    }

    async fn open_session(
        &self,
        input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        let config = &input.instance_config;
        let parsed = parse_instance_config_for(config, &self.extra_driver_kinds)?;
        let plan = self.plan_for(config, input.storage_layout);
        plan.prepare()
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!(
                    "cannot prepare ACP sandbox at {}: {error}",
                    plan.root().display()
                ),
            })?;
        let launch = resolve_launch(config, &parsed, &self.registry, &plan)?;
        let adapter = AdapterRuntime::with_packer(
            config.clone(),
            generic_capabilities(),
            Arc::clone(&self.packer),
        )?;
        let cwd = canonicalize_workspace(&input.cwd)?;
        let child_env = self.build_launch_environment(config, &plan, &launch);
        let ephemeral = input.is_ephemeral();

        let mut options = AcpRuntimeOptions::new(
            input.thread_id,
            input.provider_session_id,
            config.instance_id.clone(),
            cwd.clone(),
        );
        options.capabilities = generic_capabilities();
        options.child_environment = child_env.clone();
        options.protocol_log_dir = Some(plan.data().join("acp-logs"));
        options.client = AcpClientOptions {
            extra_roots: input
                .extra_roots
                .iter()
                .filter_map(|root| canonicalize_workspace(root).ok())
                .collect(),
            client_name: if ephemeral {
                INTERNAL_TASK_CLIENT_NAME.to_string()
            } else {
                AcpClientOptions::default().client_name
            },
            // Explicitly empty: an internal one-shot task mounts no MCP server, and a
            // persistent session mounts only what the caller configured.
            mcp_servers: Vec::new(),
            // Safety lock ②: an internal one-shot task refuses every reverse RPC that could
            // produce a tool side effect; only a session a human is driving opts into the
            // interactive surface, and it does so explicitly.
            tool_policy: if ephemeral {
                ToolPolicy::LockedDown
            } else {
                ToolPolicy::Interactive
            },
            ..AcpClientOptions::default()
        };

        let spawn = AcpSpawnSpec {
            program: launch.program,
            args: launch.args,
            env: child_env,
            cwd: cwd.clone(),
        };
        let runtime = Arc::new(
            self.connector
                .connect(options, spawn, self.flavor_hook.clone())
                .await?,
        );
        let created = match input.resume_native_thread_id {
            Some(native) => {
                let native = SessionId::new(native);
                match runtime.load_session(native.clone(), cwd.clone()).await {
                    Ok(()) => NewSessionResponse::new(native),
                    Err(_) => {
                        runtime
                            .new_session_with_cold_start_retry(cwd.clone())
                            .await?
                    }
                }
            }
            None => {
                runtime
                    .new_session_with_cold_start_retry(cwd.clone())
                    .await?
            }
        };
        if ephemeral {
            relock_session_permissions(&runtime, &created).await;
        }
        Ok(Box::new(GenericAcpSession::new(
            runtime,
            adapter,
            cwd,
            created.session_id,
        )))
    }
}

impl GenericAcpDriver {
    fn plan(&self, config: &ProviderInstanceConfig) -> crate::sandbox::SandboxPlan {
        self.plan_for(config, config.storage_layout)
    }

    fn plan_for(
        &self,
        config: &ProviderInstanceConfig,
        layout: StorageLayout,
    ) -> crate::sandbox::SandboxPlan {
        let host_home = dirs::home_dir();
        let sandbox_layout = self
            .sandbox_layout
            .unwrap_or_else(|| sandbox_layout_for(layout));
        plan_layout(
            self.app_data_root(),
            &config.instance_id,
            sandbox_layout,
            host_home.as_deref(),
            self.native_config_dir.as_deref(),
        )
    }

    /// Prepares the instance sandbox off the async runtime.
    async fn prepare_sandbox(&self, plan: &SandboxPlan) -> Result<(), ProviderError> {
        let prepared_plan = plan.clone();
        let root_display = plan.root().display().to_string();
        tokio::task::spawn_blocking(move || prepared_plan.prepare())
            .await
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!("ACP sandbox preparation task failed at {root_display}: {error}"),
            })?
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!("cannot prepare ACP sandbox at {root_display}: {error}"),
            })
    }

    /// Runs the full two-phase active probe and returns both the handshake truth and the models.
    async fn run_active_probe(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<ActiveProbeOutcome, ProviderError> {
        let parsed = parse_instance_config_for(config, &self.extra_driver_kinds)?;
        let plan = self.plan(config);
        self.prepare_sandbox(&plan).await?;
        let discovery_dir = ProbeScratchDir::create(&app_cache_root());
        let outcome = self
            .run_model_discovery(config, &parsed, &plan, discovery_dir.path())
            .await;
        // Dropping the scratch directory deletes it, whether or not the handshake succeeded.
        // `run_model_discovery` has already waited for the child to exit, so nothing can
        // recreate files after this point.
        drop(discovery_dir);
        outcome
    }

    /// Connects in `discovery_dir` and performs phase 1 only: a bare `initialize`.
    async fn run_handshake(
        &self,
        config: &ProviderInstanceConfig,
        parsed: &GenericAcpConfig,
        plan: &SandboxPlan,
        discovery_dir: &Path,
    ) -> Result<CapabilityProbe, ProviderError> {
        let (runtime, _cwd) = self
            .connect_for_probe(config, parsed, plan, discovery_dir)
            .await?;
        let handshake = runtime.handshake().clone();
        runtime.close().await;
        runtime.wait_for_process_exit(PROCESS_EXIT_TIMEOUT).await;
        Ok(handshake)
    }

    /// Performs an active ACP handshake in `discovery_dir` and extracts the advertised models.
    async fn run_model_discovery(
        &self,
        config: &ProviderInstanceConfig,
        parsed: &GenericAcpConfig,
        plan: &SandboxPlan,
        discovery_dir: &Path,
    ) -> Result<ActiveProbeOutcome, ProviderError> {
        let (runtime, cwd) = self
            .connect_for_probe(config, parsed, plan, discovery_dir)
            .await?;
        let handshake = runtime.handshake().clone();
        let (models, native_session_id, session_deleted) =
            discover_models_from_runtime(&runtime, &cwd).await?;
        runtime.close().await;
        runtime.wait_for_process_exit(PROCESS_EXIT_TIMEOUT).await;
        let receipt = agent_contracts::ProbeSessionReceipt {
            driver: config.driver.clone(),
            instance_id: config.instance_id.clone(),
            native_session_id,
            origin: "active_probe".to_string(),
            execution_purpose: None,
            session_deleted,
            created_at: chrono::Utc::now(),
        };
        Ok(ActiveProbeOutcome {
            models,
            handshake,
            receipt,
        })
    }

    /// Spawns the agent in a canonicalized throw-away workspace with no host MCP servers.
    async fn connect_for_probe(
        &self,
        config: &ProviderInstanceConfig,
        parsed: &GenericAcpConfig,
        plan: &SandboxPlan,
        discovery_dir: &Path,
    ) -> Result<(AcpSessionRuntime, PathBuf), ProviderError> {
        let launch = resolve_launch(config, parsed, &self.registry, plan)?;
        let child_env = self.build_launch_environment(config, plan, &launch);
        // A probe must never run in a symlinked or relative path: the agent resolves its own
        // state relative to `cwd`, and a canonical path is what makes teardown predictable.
        let cwd = canonicalize_workspace(discovery_dir)?;
        let mut options = AcpRuntimeOptions::new(
            discovery_thread_id()?,
            discovery_session_id()?,
            config.instance_id.clone(),
            cwd.clone(),
        );
        options.child_environment = child_env.clone();
        // Explicitly empty: a probe must not mount any host MCP server into the agent.
        options.client = AcpClientOptions {
            mcp_servers: Vec::new(),
            extra_roots: Vec::new(),
            // A probe is an internal task: it must have no tool surface at all, so it states
            // the locked-down policy rather than inheriting whatever the default happens to be.
            tool_policy: ToolPolicy::LockedDown,
            ..AcpClientOptions::default()
        };
        let spawn = AcpSpawnSpec {
            program: launch.program,
            args: launch.args,
            env: child_env,
            cwd: cwd.clone(),
        };
        let runtime = self
            .connector
            .connect(options, spawn, self.flavor_hook.clone())
            .await?;
        Ok((runtime, cwd))
    }
}

/// Runs one throwaway session, reads its config options, and removes it again.
///
/// Teardown order is close → delete → (caller) wait for process exit. `session/delete` is what
/// actually keeps the probe session out of the agent's own history, and it is only attempted
/// when phase 1 confirmed the agent declares it.
async fn discover_models_from_runtime(
    runtime: &AcpSessionRuntime,
    cwd: &Path,
) -> Result<(Result<Vec<ModelDescriptor>, ProviderError>, String, bool), ProviderError> {
    let session = runtime
        .new_session_with_cold_start_retry(cwd.to_path_buf())
        .await?;
    let native_session_id = session.session_id.to_string();
    let config_options = session.config_options.as_deref().unwrap_or(&[]);
    let models = models_from_config_options(config_options);
    if runtime.supports_session_close() {
        if let Err(error) = runtime.close_session(session.session_id.clone()).await {
            tracing::warn!(
                action = "generic_acp.discover_models.session_close_warning",
                error = %error,
                "ACP discovery session could not be closed cleanly"
            );
        }
    }
    let mut session_deleted = false;
    if runtime.supports_session_delete() {
        match runtime
            .delete_session(session.session_id.clone(), SESSION_DELETE_TIMEOUT)
            .await
        {
            Ok(deleted) => {
                session_deleted = deleted;
            }
            Err(error) => {
                tracing::warn!(
                    action = "generic_acp.discover_models.session_delete_warning",
                    error = %error,
                    "ACP discovery session could not be deleted from the agent's history"
                );
            }
        }
    }
    Ok((models, native_session_id, session_deleted))
}

/// Maps ACP session config options onto model descriptors.
///
/// The `model` select becomes the model list; every other advertised option (reasoning level,
/// session mode, model configuration) rides along as a [`ProviderOptionDescriptor`]. Models are
/// deduplicated by slug so callers can merge them with cached lists without a third merge rule.
fn models_from_config_options(
    options: &[SessionConfigOption],
) -> Result<Vec<ModelDescriptor>, ProviderError> {
    let Some(model_option) = options.iter().find(|option| is_model_option(option)) else {
        return Err(ProviderError::UnsupportedCapability {
            capability: "dynamic_model_discovery".to_string(),
            message: "the agent did not advertise a `model` session config option".to_string(),
        });
    };
    let SessionConfigKind::Select(select) = &model_option.kind else {
        return Err(ProviderError::Protocol {
            operation: "session_model_catalog_invalid".to_string(),
            message: "the `model` session config option is not a single-select".to_string(),
            retryable: false,
        });
    };
    let current = select.current_value.to_string();
    let entries: Vec<&SessionConfigSelectOption> = match &select.options {
        SessionConfigSelectOptions::Ungrouped(entries) => entries.iter().collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter())
            .collect(),
        _ => Vec::new(),
    };
    let extra_options: Vec<ProviderOptionDescriptor> = options
        .iter()
        .filter(|option| !is_model_option(option))
        .filter_map(convert_config_option)
        .collect();
    let mut seen = std::collections::HashSet::new();
    let mut models = Vec::new();
    for entry in entries {
        let slug = entry.value.to_string();
        if !seen.insert(slug.clone()) {
            continue;
        }
        let name = if entry.name.trim().is_empty() {
            slug.clone()
        } else {
            entry.name.clone()
        };
        let mut model = ModelDescriptor::simple(slug.clone(), name);
        model.is_default = slug == current;
        model.option_descriptors = extra_options.clone();
        models.push(model);
    }
    if models.is_empty() {
        return Err(ProviderError::Protocol {
            operation: "session_model_catalog_empty".to_string(),
            message: "the agent reported an empty model list".to_string(),
            retryable: false,
        });
    }
    Ok(models)
}

/// Forces a freshly created one-shot session back into an approval-required permission mode.
///
/// The recognition is a declarative predicate owned by the contract layer, so this function
/// contains no driver or agent name. When nothing is confidently recognised the session
/// continues: locks ② and ③ still prevent any tool side effect.
async fn relock_session_permissions(runtime: &AcpSessionRuntime, session: &NewSessionResponse) {
    let options: Vec<PermissionLockOption> = session
        .config_options
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter_map(permission_lock_option)
        .collect();
    match plan_permission_relock(&options) {
        PermissionRelock::Relock { option_id, value } => {
            if let Err(error) = runtime
                .set_config_option(session.session_id.clone(), &option_id, &value)
                .await
            {
                tracing::warn!(
                    action = "generic_acp.permission_relock_failed",
                    option_id = %option_id,
                    error = %error,
                    "could not force the session permission mode back to approval-required"
                );
            }
        }
        PermissionRelock::Unrecognized => {
            tracing::warn!(
                action = "generic_acp.permission_relock_unrecognized",
                "no permission selector could be confidently recognised; continuing without a re-lock"
            );
        }
        PermissionRelock::NoSelector | PermissionRelock::AlreadyLocked { .. } => {}
    }
}

/// Projects one ACP session config option onto the contract-layer predicate input.
fn permission_lock_option(option: &SessionConfigOption) -> Option<PermissionLockOption> {
    let SessionConfigKind::Select(select) = &option.kind else {
        return None;
    };
    let values: Vec<String> = match &select.options {
        SessionConfigSelectOptions::Ungrouped(entries) => entries
            .iter()
            .map(|entry| entry.value.to_string())
            .collect(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter())
            .map(|entry| entry.value.to_string())
            .collect(),
        _ => Vec::new(),
    };
    Some(PermissionLockOption {
        id: option.id.to_string(),
        name: option.name.clone(),
        category: option
            .category
            .as_ref()
            .and_then(|category| serde_json::to_value(category).ok())
            .and_then(|value| value.as_str().map(str::to_string)),
        current_value: select.current_value.to_string(),
        values,
    })
}

fn is_model_option(option: &SessionConfigOption) -> bool {
    option.id.to_string() == "model"
        || matches!(&option.category, Some(SessionConfigOptionCategory::Model))
}

impl GenericAcpDriver {
    /// Builds the child environment from the sandbox plan plus launch-spec overrides.
    ///
    /// The optional vendor policy runs **last**: a wrapper driver must be able to strip a
    /// variable the host exported, which no earlier layer can express.
    fn build_launch_environment(
        &self,
        config: &ProviderInstanceConfig,
        plan: &SandboxPlan,
        launch: &LaunchSpec,
    ) -> BTreeMap<String, String> {
        let host_env: BTreeMap<String, String> = std::env::vars().collect();
        let mut child_env = build_child_environment(&host_env, config, plan);
        let declared_override_keys: std::collections::HashSet<String> = config
            .env_overrides
            .iter()
            .map(|var| var.name.to_ascii_uppercase())
            .collect();
        for (key, value) in &launch.env {
            if !declared_override_keys.contains(&key.to_ascii_uppercase()) {
                child_env.insert(key.clone(), value.clone());
            }
        }
        if let Some(policy) = self.env_policy.as_deref() {
            policy.apply(&mut child_env, config);
        }
        child_env
    }
}

fn discovery_thread_id() -> Result<ThreadId, ProviderError> {
    ThreadId::parse("model-discovery").map_err(|error| ProviderError::Validation {
        message: format!("invalid ACP discovery thread id: {error}"),
    })
}

fn discovery_session_id() -> Result<ProviderSessionId, ProviderError> {
    ProviderSessionId::parse("model-discovery").map_err(|error| ProviderError::Validation {
        message: format!("invalid ACP discovery session id: {error}"),
    })
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
