//! Strict generic ACP driver: any ACP-compliant agent, zero vendor branching.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agent_client_protocol::schema::v1::SessionId;
use agent_contracts::{
    DriverKind, ModelDescriptor, OpenSessionRequest, PermissionMode, ProbeMode, ProviderAdapter,
    ProviderCapabilities, ProviderError, ProviderInstanceConfig, ProviderSession,
    ProviderStatusSnapshot, StorageLayout,
};
use async_trait::async_trait;

use super::config::{parse_instance_config, resolve_launch};
use super::registry::AcpRegistry;
use super::session::GenericAcpSession;
use crate::acp::{
    AcpClientOptions, AcpRuntimeOptions, AcpSessionRuntime, AcpSpawnSpec, SharedAcpFlavorHook,
};
use crate::core::{canonicalize_workspace, passive_status, AdapterRuntime};
use crate::sandbox::{build_child_environment, plan_layout};

/// Generic ACP driver serving registry agents and user-provided local ACP commands.
pub struct GenericAcpDriver {
    app_data_root: PathBuf,
    registry: Arc<AcpRegistry>,
    packer: Arc<dyn agent_contracts::PromptPacker>,
    flavor_hook: Option<SharedAcpFlavorHook>,
}

impl GenericAcpDriver {
    /// Builds a driver with the built-in registry and the T3-compatible prompt packer.
    pub fn new(app_data_root: impl Into<PathBuf>) -> Self {
        Self {
            app_data_root: app_data_root.into(),
            registry: Arc::new(AcpRegistry::builtin()),
            packer: Arc::new(agent_contracts::T3CompatPacker),
            flavor_hook: None,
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
        _mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        let parsed = parse_instance_config(config)?;
        let plan = self.plan(config);
        let launch = resolve_launch(config, &parsed, &self.registry, &plan)?;
        Ok(passive_status(
            config,
            &generic_capabilities(),
            &launch.program,
        ))
    }

    async fn discover_models(
        &self,
        _config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        Ok(Vec::new())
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
        let host_env: BTreeMap<String, String> = std::env::vars().collect();
        let mut child_env = build_child_environment(&host_env, config, &plan);
        let declared_override_keys: std::collections::HashSet<String> = config
            .env_overrides
            .iter()
            .map(|var| var.name.to_ascii_uppercase())
            .collect();
        for (key, value) in launch.env {
            if !declared_override_keys.contains(&key.to_ascii_uppercase()) {
                child_env.insert(key, value);
            }
        }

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
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
