//! First-class CodeBuddy ACP driver.
//!
//! CodeBuddy speaks plain ACP, so the protocol implementation is the generic ACP driver's. What
//! this module owns is everything vendor-specific: the per-instance in-memory token, the
//! region-aware endpoint switch, the legacy token-descriptor strip list and the thin
//! `CODEBUDDY_CONFIG_DIR` overlay that keeps the machine's default sign-in untouched.

pub mod env;
pub mod ephemeral_sandbox;
pub mod home;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use agent_contracts::{
    CapabilityProbe, DriverKind, ModelDescriptor, OpenSessionRequest, ProbeMode, ProviderAdapter,
    ProviderCapabilities, ProviderError, ProviderInstanceConfig, ProviderSession,
    ProviderStatusSnapshot,
};
use async_trait::async_trait;

use super::generic_acp::driver::{DriverEnvironmentPolicy, GenericAcpDriver};
use crate::sandbox::SandboxLayout;

use env::apply_codebuddy_environment;
use ephemeral_sandbox::{
    disposable_codebuddy_inner, DisposableCodeBuddySandbox, SandboxedCodeBuddySession,
};
use home::{materialize_codebuddy_overlay, resolve_codebuddy_home_layout, CodeBuddyHomeLayout};

/// Environment policy applied last for every CodeBuddy child process.
struct CodeBuddyEnvironmentPolicy {
    host_home: PathBuf,
}

impl DriverEnvironmentPolicy for CodeBuddyEnvironmentPolicy {
    fn apply(&self, env: &mut BTreeMap<String, String>, config: &ProviderInstanceConfig) {
        let layout = resolve_codebuddy_home_layout(config, &self.host_home);
        apply_codebuddy_environment(env, config, &layout);
    }
}

/// CodeBuddy driver: an auth-overlay ACP driver with a vendor-owned environment policy.
pub struct CodeBuddyDriver {
    inner: GenericAcpDriver,
    app_data_root: PathBuf,
    host_home: PathBuf,
}

impl CodeBuddyDriver {
    /// Builds a driver rooted at `app_data_root`, using `host_home` as the native anchor.
    pub fn new(app_data_root: impl Into<PathBuf>, host_home: impl Into<PathBuf>) -> Self {
        let app_data_root = app_data_root.into();
        let host_home = host_home.into();
        let inner = GenericAcpDriver::new(&app_data_root)
            .with_driver_kind(DriverKind::CodeBuddy)
            .with_sandbox_layout(SandboxLayout::AuthOverlay, None)
            .with_environment_policy(Arc::new(CodeBuddyEnvironmentPolicy {
                host_home: host_home.clone(),
            }));
        Self {
            inner,
            app_data_root,
            host_home,
        }
    }

    fn layout(&self, config: &ProviderInstanceConfig) -> CodeBuddyHomeLayout {
        resolve_codebuddy_home_layout(config, &self.host_home)
    }

    /// Normalizes a CodeBuddy instance config onto the strict `GenericAcpConfig` contract.
    ///
    /// - Promotes `driver_config.region` onto `config.region` when unset and drops unknown
    ///   vendor keys so `GenericAcpConfig`'s `deny_unknown_fields` never fails valid accounts.
    /// - Fills `command` with the discovered `codebuddy` / `codebuddy-code` binary when neither
    ///   `agent`, `command`, nor `binary_override_path` is set.
    /// - Ensures `--acp` is passed unless the caller already included it.
    fn normalize_config(&self, config: &ProviderInstanceConfig) -> ProviderInstanceConfig {
        let mut normalized = config.clone();
        let mut sanitized = serde_json::Map::new();
        if let Some(serde_json::Value::Object(raw)) = config.driver_config.as_ref() {
            if normalized
                .region
                .as_deref()
                .is_none_or(|r| r.trim().is_empty())
            {
                if let Some(region) = raw
                    .get("region")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                {
                    normalized.region = Some(region.to_string());
                }
            }
            for key in [
                "agent",
                "command",
                "args",
                "env",
                "distributionPreference",
                "authMethod",
            ] {
                if let Some(value) = raw.get(key) {
                    sanitized.insert(key.to_string(), value.clone());
                }
            }
        }
        let has_target = sanitized.contains_key("agent")
            || sanitized.contains_key("command")
            || normalized.binary_override_path.is_some();
        if !has_target {
            let resolved = which::which("codebuddy")
                .or_else(|_| which::which("codebuddy-code"))
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "codebuddy".to_string());
            sanitized.insert("command".to_string(), serde_json::Value::String(resolved));
        }
        let has_acp_flag = normalized.launch_args.iter().any(|arg| arg == "--acp")
            || sanitized
                .get("args")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|args| args.iter().any(|arg| arg.as_str() == Some("--acp")));
        if !has_acp_flag {
            match sanitized
                .entry("args".to_string())
                .or_insert_with(|| serde_json::Value::Array(Vec::new()))
            {
                serde_json::Value::Array(args) => {
                    args.push(serde_json::Value::String("--acp".to_string()));
                }
                other => {
                    *other = serde_json::json!(["--acp"]);
                }
            }
        }
        normalized.driver_config = Some(serde_json::Value::Object(sanitized));
        normalized
    }

    /// Materializes the thin overlay before any child is spawned.
    ///
    /// A structured conflict here (copied overlay, symlinked credential) must abort the launch
    /// rather than degrade into a shared-sign-in session.
    fn prepare(&self, config: &ProviderInstanceConfig) -> Result<(), ProviderError> {
        materialize_codebuddy_overlay(&self.layout(config)).map_err(|error| {
            ProviderError::RuntimeUnavailable {
                message: format!("cannot prepare CodeBuddy overlay: {error}"),
            }
        })
    }
}

#[async_trait]
impl ProviderAdapter for CodeBuddyDriver {
    fn driver_kind(&self) -> DriverKind {
        DriverKind::CodeBuddy
    }

    async fn capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<ProviderCapabilities, ProviderError> {
        let normalized = self.normalize_config(config);
        self.inner.capabilities(&normalized).await
    }

    async fn probe_capabilities(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<CapabilityProbe, ProviderError> {
        let normalized = self.normalize_config(config);
        self.prepare(&normalized)?;
        self.inner.probe_capabilities(&normalized).await
    }

    async fn probe_status(
        &self,
        config: &ProviderInstanceConfig,
        mode: ProbeMode,
    ) -> Result<ProviderStatusSnapshot, ProviderError> {
        let normalized = self.normalize_config(config);
        self.prepare(&normalized)?;
        if mode == ProbeMode::ActiveRefresh {
            let sandbox = DisposableCodeBuddySandbox::prepare(&self.layout(&normalized))?;
            let scoped =
                disposable_codebuddy_inner(&self.app_data_root, &self.host_home, sandbox.path());
            let result = scoped.probe_status(&normalized, mode).await;
            drop(sandbox);
            return result;
        }
        self.inner.probe_status(&normalized, mode).await
    }

    async fn discover_models(
        &self,
        config: &ProviderInstanceConfig,
    ) -> Result<Vec<ModelDescriptor>, ProviderError> {
        let normalized = self.normalize_config(config);
        self.prepare(&normalized)?;
        let sandbox = DisposableCodeBuddySandbox::prepare(&self.layout(&normalized))?;
        let scoped =
            disposable_codebuddy_inner(&self.app_data_root, &self.host_home, sandbox.path());
        let result = scoped.discover_models(&normalized).await;
        drop(sandbox);
        result
    }

    async fn open_session(
        &self,
        mut input: OpenSessionRequest,
    ) -> Result<Box<dyn ProviderSession>, ProviderError> {
        input.instance_config = self.normalize_config(&input.instance_config);
        self.prepare(&input.instance_config)?;
        if input.is_ephemeral() {
            let sandbox =
                DisposableCodeBuddySandbox::prepare(&self.layout(&input.instance_config))?;
            let scoped =
                disposable_codebuddy_inner(&self.app_data_root, &self.host_home, sandbox.path());
            let session = scoped.open_session(input).await?;
            return Ok(Box::new(SandboxedCodeBuddySession::new(session, sandbox)));
        }
        self.inner.open_session(input).await
    }
}

#[cfg(test)]
#[path = "codebuddy_tests.rs"]
mod tests;
