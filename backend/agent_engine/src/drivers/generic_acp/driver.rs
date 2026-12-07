//! Strict generic ACP driver: any ACP-compliant agent, zero vendor branching.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use agent_client_protocol::schema::v1::{
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectOption,
    SessionConfigSelectOptions, SessionId,
};
use agent_contracts::{
    DriverKind, ModelDescriptor, OpenSessionRequest, PermissionMode, ProbeMode, ProviderAdapter,
    ProviderCapabilities, ProviderError, ProviderHealthState, ProviderInstanceConfig,
    ProviderOptionDescriptor, ProviderSession, ProviderSessionId, ProviderStatusSnapshot,
    StorageLayout, ThreadId,
};
use async_trait::async_trait;

use super::config::{parse_instance_config, resolve_launch, GenericAcpConfig};
use super::registry::{AcpRegistry, LaunchSpec};
use super::session::GenericAcpSession;
use crate::acp::events::convert_config_option;
use crate::acp::{
    AcpClientOptions, AcpRuntimeOptions, AcpSessionRuntime, AcpSpawnSpec, SharedAcpFlavorHook,
};
use crate::core::{canonicalize_workspace, passive_status, AdapterRuntime};
use crate::sandbox::{build_child_environment, plan_layout, SandboxPlan};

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

/// Monotonic counter that keeps concurrent discovery workspaces distinct.
static DISCOVERY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Generic ACP driver serving registry agents and user-provided local ACP commands.
pub struct GenericAcpDriver {
    app_data_root: PathBuf,
    registry: Arc<AcpRegistry>,
    packer: Arc<dyn agent_contracts::PromptPacker>,
    flavor_hook: Option<SharedAcpFlavorHook>,
    connector: Arc<dyn GenericAcpRuntimeConnector>,
}

impl GenericAcpDriver {
    /// Builds a driver with the built-in registry and the T3-compatible prompt packer.
    pub fn new(app_data_root: impl Into<PathBuf>) -> Self {
        Self {
            app_data_root: app_data_root.into(),
            registry: Arc::new(AcpRegistry::builtin()),
            packer: Arc::new(agent_contracts::T3CompatPacker),
            flavor_hook: None,
            connector: Arc::new(SpawnProcessConnector),
        }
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

/// Honest declarative capabilities of any ACP-compliant agent.
///
/// ACP guarantees streaming, tool calls, permissions, elicitation, and cancellation. Features
/// that depend on optional agent capabilities (usage limits, subagents, snapshots) stay false.
pub fn generic_capabilities() -> ProviderCapabilities {
    ProviderCapabilities {
        supports_streaming: true,
        supports_reasoning_stream: true,
        supports_tool_output_stream: true,
        supports_tool_approval: true,
        supports_file_read_approval: true,
        supports_file_change_approval: true,
        supports_structured_questions: true,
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
        parse_instance_config(config)?;
        Ok(generic_capabilities())
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        let parsed = parse_instance_config(config)?;
        let plan = self.plan(config);
        let launch = resolve_launch(config, &parsed, &self.registry, &plan)?;
        let mut snapshot = passive_status(config, &generic_capabilities(), &launch.program);
        if mode == ProbeMode::Passive {
            return Ok(snapshot);
        }
        // An ACP agent has no separate health endpoint: the only honest "active" answer is a
        // real handshake. Discovery spawns the agent in a throw-away workspace, so this both
        // proves the launch vector works and returns the dynamic model catalog.
        match self.discover_models(config).await {
            Ok(models) => {
                snapshot.models = models;
                snapshot.state = ProviderHealthState::Ready;
                snapshot.available = true;
                snapshot.error_code = None;
                snapshot.message = None;
            }
            Err(error) => {
                snapshot.models.clear();
                snapshot.state = ProviderHealthState::Error;
                snapshot.available = false;
                snapshot.error_code = Some(error.error_code().to_string());
                snapshot.message = Some(error.to_string());
            }
        }
        Ok(snapshot)
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        let parsed = parse_instance_config(config)?;
        let plan = self.plan(config);
        let prepared_plan = plan.clone();
        let root_display = plan.root().display().to_string();
        tokio::task::spawn_blocking(move || prepared_plan.prepare())
            .await
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!("ACP sandbox preparation task failed at {root_display}: {error}"),
            })?
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!("cannot prepare ACP sandbox at {root_display}: {error}"),
            })?;
        let discovery_dir = discovery_workspace(&plan);
        tokio::fs::create_dir_all(&discovery_dir)
            .await
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!(
                    "cannot create ACP discovery workspace at {}: {error}",
                    discovery_dir.display()
                ),
            })?;
        let outcome = self
            .run_model_discovery(config, &parsed, &plan, &discovery_dir)
            .await;
        if let Err(error) = tokio::fs::remove_dir_all(&discovery_dir).await {
            if outcome.is_ok() {
                return Err(ProviderError::RuntimeUnavailable {
                    message: format!(
                        "cannot remove ACP discovery workspace at {}: {error}",
                        discovery_dir.display()
                    ),
                });
            }
            tracing::warn!(
                action = "generic_acp.discover_models.cleanup_warning",
                instance_id = %config.instance_id,
                workspace = %discovery_dir.display(),
                error = %error,
                "ACP model discovery failed and left a temporary workspace behind"
            );
        }
        outcome
    }

    async fn open_session(
        &self,
        input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        let config = &input.instance_config;
        let parsed = parse_instance_config(config)?;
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
        let child_env = build_launch_environment(config, &plan, &launch);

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
            ..AcpClientOptions::default()
        };

        let spawn = AcpSpawnSpec {
            program: launch.program,
            args: launch.args,
            env: child_env,
            cwd: cwd.clone(),
        };
        let runtime = Arc::new(
            AcpSessionRuntime::spawn_process_with_hook(options, spawn, self.flavor_hook.clone())
                .await?,
        );
        let session_id = match input.resume_native_thread_id {
            Some(native) => {
                let native = SessionId::new(native);
                match runtime.load_session(native.clone(), cwd.clone()).await {
                    Ok(()) => native,
                    Err(_) => runtime.new_session(cwd.clone()).await?.session_id,
                }
            }
            None => runtime.new_session(cwd.clone()).await?.session_id,
        };
        Ok(Box::new(GenericAcpSession::new(
            runtime, adapter, cwd, session_id,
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
        plan_layout(
            self.app_data_root(),
            &config.instance_id,
            layout,
            host_home.as_deref(),
        )
    }

    /// Performs an active ACP handshake in `discovery_dir` and extracts the advertised models.
    async fn run_model_discovery(
        &self,
        config: &ProviderInstanceConfig,
        parsed: &GenericAcpConfig,
        plan: &SandboxPlan,
        discovery_dir: &Path,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        let launch = resolve_launch(config, parsed, &self.registry, plan)?;
        let child_env = build_launch_environment(config, plan, &launch);
        let cwd = discovery_dir.to_path_buf();
        let mut options = AcpRuntimeOptions::new(
            discovery_thread_id()?,
            discovery_session_id()?,
            config.instance_id.clone(),
            cwd.clone(),
        );
        options.capabilities = generic_capabilities();
        options.child_environment = child_env.clone();
        options.client = AcpClientOptions::default();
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
        let outcome = discover_models_from_runtime(&runtime, &cwd).await;
        runtime.close().await;
        outcome
    }
}

/// Runs one throwaway session, reads its config options, and closes it.
async fn discover_models_from_runtime(
    runtime: &AcpSessionRuntime,
    cwd: &Path,
) -> Result<Vec<ModelDescriptor>, ProviderError> {
    let session = runtime.new_session(cwd.to_path_buf()).await?;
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
    models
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

fn is_model_option(option: &SessionConfigOption) -> bool {
    option.id.to_string() == "model"
        || matches!(&option.category, Some(SessionConfigOptionCategory::Model))
}

/// Builds the child environment from the sandbox plan plus launch-spec overrides.
fn build_launch_environment(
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
    child_env
}

/// Allocates a unique empty workspace under the instance cache for one discovery handshake.
fn discovery_workspace(plan: &SandboxPlan) -> PathBuf {
    let sequence = DISCOVERY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    plan.cache()
        .join("model-discovery")
        .join(format!("{}-{sequence}", std::process::id()))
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
